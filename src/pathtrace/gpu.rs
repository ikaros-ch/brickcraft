//! The path tracer on the graphics card (`trace.wgsl`, a compute shader): the same scene, BVH,
//! materials and lights as the CPU version, one sample per pixel per pass, read back now and
//! then for the preview and at the end for the denoiser. Any card wgpu runs on (Vulkan, DX12,
//! Metal); errors send the render back to the CPU.

use super::*;
use eframe::egui_wgpu::wgpu;
use wgpu::util::DeviceExt;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

fn v4(v: Vec3, w: f32) -> [f32; 4] {
    [v.x, v.y, v.z, w]
}

/// Reads a storage buffer of vec4s back from the card.
fn read(dev: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::Buffer, n: usize) -> Result<Vec<[f32; 4]>, String> {
    let size = (n * 16) as u64;
    let staging = dev.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = dev.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(src, 0, &staging, 0, size);
    queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    dev.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let data = staging.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
    Ok(bytemuck::cast_slice::<u8, [f32; 4]>(&data).to_vec())
}

/// The graphics cards on this computer, software adapters left out: each card once (by name,
/// through the backend most likely to work: DirectX 12 before Vulkan, because Vulkan on one
/// Intel card crashed the program), in a steady order. Index 0 of the render setting
/// means "the best one automatically", so card k here is setting k + 1.
/// An instance over the main backends only: the old OpenGL one adds copies of the same cards
/// and has crashed on some systems while listing them.
fn primary_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY, ..wgpu::InstanceDescriptor::new_without_display_handle() })
}

fn card_list(inst: &wgpu::Instance) -> Vec<wgpu::Adapter> {
    let rank = |b: wgpu::Backend| match b {
        wgpu::Backend::Vulkan => 1,
        wgpu::Backend::Dx12 => 0,
        wgpu::Backend::Metal => 2,
        _ => 3,
    };
    let mut all: Vec<wgpu::Adapter> = block_on(inst.enumerate_adapters(wgpu::Backends::PRIMARY)).into_iter().filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu).collect();
    all.sort_by_key(|a| rank(a.get_info().backend));
    let mut seen = std::collections::HashSet::new();
    all.retain(|a| seen.insert(a.get_info().name));
    all.sort_by_key(|a| a.get_info().name);
    all
}

/// Names for the card chooser, in the order the render setting counts them.
pub fn cards() -> Vec<String> {
    card_list(&primary_instance()).iter().map(|a| {
        let i = a.get_info();
        let kind = match i.device_type {
            wgpu::DeviceType::DiscreteGpu => "discrete",
            wgpu::DeviceType::IntegratedGpu => "integrated",
            wgpu::DeviceType::VirtualGpu => "virtual",
            _ => "other",
        };
        format!("{} ({kind})", i.name)
    }).collect()
}

/// Renders on the graphics card; Err when there is none, or it can't hold the scene.
pub fn render(scene: &Scene, cam: &Camera, set: Settings, cancel: &AtomicBool, report: &mut dyn FnMut(&Progress) -> bool) -> Result<(image::RgbaImage, String), String> {
    if scene.tris.is_empty() {
        return Err("nothing to draw".into());
    }
    let started = std::time::Instant::now();
    let inst = if set.gpu_index > 0 { primary_instance() } else { wgpu::Instance::default() };
    // The card chosen in the render window; when it has gone away (or none was chosen) the best one.
    let chosen = (set.gpu_index > 0).then(|| card_list(&inst).into_iter().nth(set.gpu_index as usize - 1)).flatten();
    // (the tests can have Windows' own stand-in for a card, which works on the processor)
    let stand_in = std::env::var_os("BRICKCRAFT_SOFTWARE_CARD").is_some();
    let chosen = if stand_in { block_on(inst.enumerate_adapters(wgpu::Backends::DX12)).into_iter().find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu) } else { chosen };
    let adapter = match chosen {
        Some(a) => a,
        None => block_on(inst.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, ..Default::default() })).map_err(|e| format!("no graphics card: {e}"))?,
    };
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu && !stand_in {
        return Err("only a software adapter".into());
    }
    let lim = adapter.limits();
    let (dev, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: lim.clone(), ..Default::default() })).map_err(|e| format!("graphics card: {e}"))?;
    let (w, h) = (set.width.clamp(16, 8192), set.height.clamp(16, 8192));
    let n = (w * h) as usize;
    let max_bind = lim.max_storage_buffer_binding_size as u64;
    let tri_bytes = (scene.tris.len() * 96).max(scene.plates.as_ref().map_or(0, |p| p.data.len() * 4)) as u64;
    if tri_bytes > max_bind || (n * 16) as u64 > max_bind {
        return Err(format!("the scene or picture is too big for the card ({} MB allowed)", max_bind >> 20));
    }
    // The scene, packed as vec4s (indices bit-cast into the spare w).
    let tris: Vec<[f32; 4]> = scene.tris.iter().flat_map(|t| [v4(t.v[0], f32::from_bits(t.mat)), v4(t.v[1], 0.0), v4(t.v[2], 0.0), v4(t.n[0], 0.0), v4(t.n[1], 0.0), v4(t.n[2], 0.0)]).collect();
    let nodes: Vec<[f32; 4]> = scene.nodes.iter().flat_map(|nd| [v4(nd.lo, f32::from_bits(nd.start)), v4(nd.hi, f32::from_bits(nd.count))]).collect();
    let kind = |k: Kind| match k {
        Kind::Plastic => 0.0,
        Kind::Glass => 1.0,
        Kind::Metal => 2.0,
        Kind::Rubber => 3.0,
    };
    let mats: Vec<[f32; 4]> = scene.mats.iter().flat_map(|m| [v4(m.albedo, kind(m.kind)), [m.rough, m.f0, 0.0, 0.0], v4(m.emit, m.cast)]).collect();
    let storage = |label: &str, data: &[[f32; 4]]| dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(data), usage: wgpu::BufferUsages::STORAGE });
    // The lit faces; a buffer can't be empty.
    let mut lamps: Vec<[f32; 4]> = scene.lamps.iter().map(|l| [f32::from_bits(l.0), l.1, 0.0, 0.0]).collect();
    lamps.resize(lamps.len().max(1), [0.0; 4]);
    let (tri_buf, node_buf, mat_buf, lamp_buf) = (storage("tris", &tris), storage("nodes", &nodes), storage("mats", &mats), storage("lamps", &lamps));
    let out = |label: &str| dev.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: (n * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let laid = scene.plates.as_ref().map_or(&[0u32][..], |p| &p.data);
    let laid_buf = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("plates"), contents: bytemuck::cast_slice(laid), usage: wgpu::BufferUsages::STORAGE });
    let (acc_buf, alb_buf, nrm_buf) = (out("acc"), out("albedo"), out("normal"));

    let aspect = w as f32 / h as f32;
    let view_dir = -cam.dir();
    let ls = lights(&set, view_dir);
    let (lt, lb) = basis(view_dir);
    let lens = if cam.ortho { 0.0 } else { set.aperture.clamp(0.0, 1.0) * cam.dist * 0.012 };
    let bg = match set.background {
        Background::Colour(c) => Vec3::new(srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])),
        _ => Vec3::ZERO,
    };
    let bg_kind = match set.background {
        Background::Environment => 0u32,
        Background::Colour(_) => 1,
        Background::Transparent => 2,
    };
    let light = |k: usize| ls.get(k).map(|l| (v4(l.dir, l.cos_max), v4(l.radiance, 0.0))).unwrap_or(([0.0, -1.0, 0.0, 1.0], [0.0; 4]));
    let uniforms = |pass: u32| -> Vec<u8> {
        let mut b: Vec<u8> = Vec::with_capacity(256);
        let inv = cam.view_proj(aspect).inverse();
        b.extend_from_slice(bytemuck::cast_slice(&inv.to_cols_array()));
        for v in [v4(view_dir, lens), v4(lt, set.focus.unwrap_or(cam.dist).max(1.0)), v4(lb, if cam.ortho { 1.0 } else { 0.0 })] {
            b.extend_from_slice(bytemuck::cast_slice(&v));
        }
        let lighting = match set.lighting {
            Lighting::Studio => 0u32,
            Lighting::Daylight => 1,
            Lighting::Dark => 2,
            Lighting::Black => 3,
            Lighting::Night => 4,
            Lighting::Sunset => 5,
            Lighting::Cloudy => 6,
        };
        for v in [[w, h, pass, set.bounces.max(1)], [lighting, bg_kind, set.floor as u32, ls.len().min(2) as u32]] {
            b.extend_from_slice(bytemuck::cast_slice(&v));
        }
        b.extend_from_slice(bytemuck::cast_slice(&v4(bg, set.floor_at.unwrap_or(scene.hi.y))));
        let (l0, l1) = (light(0), light(1));
        for v in [l0.0, l0.1, l1.0, l1.1] {
            b.extend_from_slice(bytemuck::cast_slice(&v));
        }
        let (g, reach) = (scene.ground, super::corner_reach(cam));
        let kind = g.map(|g| if g.holes { 2u32 } else { 1 }).unwrap_or(0);
        b.extend_from_slice(bytemuck::cast_slice(&[scene.env_mat, kind, scene.lamps.len() as u32, 0]));
        let (gp, ga) = g.map(|g| ([g.y, g.ox, g.oz, reach], v4(g.albedo, 0.0))).unwrap_or(([0.0, 0.0, 0.0, reach], [0.0; 4]));
        b.extend_from_slice(bytemuck::cast_slice(&gp));
        b.extend_from_slice(bytemuck::cast_slice(&ga));
        let (n, at) = scene.plates.as_ref().map_or(([0u32; 4], [1.0f32, 0.0, 0.0, 0.0]), |p| ([p.wide, p.deep, p.most, 0], [p.turn[0], p.turn[1], p.low[0], p.low[1]]));
        b.extend_from_slice(bytemuck::cast_slice(&n));
        b.extend_from_slice(bytemuck::cast_slice(&at));
        b.extend_from_slice(bytemuck::cast_slice(&[PLATES.0, PLATES.1, set.clouds, set.corners.clamp(0.0, 1.0)]));
        b.extend_from_slice(bytemuck::cast_slice(&scene.heart));
        b
    };
    let ubuf = dev.create_buffer(&wgpu::BufferDescriptor { label: Some("u"), size: uniforms(0).len() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    // (only what Play's ground needs: without it the card gets ready sooner)
    let source = if scene.plates.is_some() { concat!(include_str!("trace.wgsl"), include_str!("plates.wgsl")) } else { concat!(include_str!("trace.wgsl"), "\nvar<private> met_t: f32;\nvar<private> met_n: vec3<f32>;\nfn plates_colour() -> vec3<f32> { return vec3<f32>(0.0); }\nfn plates_hit(o: vec3<f32>, d: vec3<f32>, tmax: f32) -> bool { return false; }\n") };
    let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("trace"), source: wgpu::ShaderSource::Wgsl(source.into()) });
    let pipeline = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("trace"), layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
    let layout = pipeline.get_bind_group_layout(0);
    let entries: Vec<wgpu::BindGroupEntry> = [&ubuf, &tri_buf, &node_buf, &mat_buf, &acc_buf, &alb_buf, &nrm_buf, &lamp_buf, &laid_buf].iter().take(if scene.plates.is_some() { 9 } else { 8 }).enumerate().map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() }).collect();
    let group = dev.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("trace"), layout: &layout, entries: &entries });

    let passes = set.samples.max(1);
    let mut prog = Progress { total: passes, ..Default::default() };
    let mut last = std::time::Instant::now();
    let mut done = 0;
    // The denoiser's guides (first surface colour and normal), read once after the first pass
    // so previews come out denoised too.
    let mut guides: Option<(Vec<Vec3>, Vec<Vec3>)> = None;
    for pass in 0..passes {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        queue.write_buffer(&ubuf, 0, &uniforms(pass));
        let mut enc = dev.create_command_encoder(&Default::default());
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_pipeline(&pipeline);
            cp.set_bind_group(0, &group, &[]);
            cp.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        queue.submit([enc.finish()]);
        // Wait each pass: keeps the card responsive and a pass short enough for the driver.
        dev.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(|e| e.to_string())?;
        done = pass + 1;
        if set.denoise && guides.is_none() {
            let to3 = |v: Vec<[f32; 4]>| v.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect::<Vec<_>>();
            guides = Some((to3(read(&dev, &queue, &alb_buf, n)?), to3(read(&dev, &queue, &nrm_buf, n)?)));
        }
        if last.elapsed().as_millis() > if set.preview { 90 } else { 500 } || pass == 0 {
            let acc = read(&dev, &queue, &acc_buf, n)?;
            prog.passes = done;
            prog.seconds = started.elapsed().as_secs_f32();
            prog.image = Some(finish(&acc, done, w, h, set.exposure, guides.as_ref().filter(|_| set.preview).map(|g| (g.0.as_slice(), g.1.as_slice()))));
            if !report(&prog) {
                break;
            }
            last = std::time::Instant::now();
        }
    }
    let acc = read(&dev, &queue, &acc_buf, n)?;
    let (alb, nrm) = if set.denoise { (read(&dev, &queue, &alb_buf, n)?, read(&dev, &queue, &nrm_buf, n)?) } else { (Vec::new(), Vec::new()) };
    let to3 = |v: &Vec<[f32; 4]>| v.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect::<Vec<_>>();
    let (alb, nrm) = (to3(&alb), to3(&nrm));
    let img = finish(&acc, done.max(1), w, h, set.exposure, if set.denoise { Some((&alb, &nrm)) } else { None });
    Ok((img, info.name))
}
