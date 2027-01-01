<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/wordmark.png"><img src="assets/wordmark-dark.png" alt="BrickCraft" width="520"></picture></p>

# Brickcraft

An open-source common-bricks CAD and building-instructions editor written in Rust
(egui + wgpu, LDraw parsing with `weldr`).

- **Brick Creator** tab: a part-making workspace laid out like PartDesigner (Shape and Connectivity modes; Select, Element, Brick, Stud, Bottom, Acc., Hole, Decal, Light spot, Eraser tools; drag on the grid to draw; real holes; `.part` files; Export to Studio). Start it directly with `--creator`.
- Opens and saves BrickLink Studio `.io` files (plain and legacy password-protected),
  LDraw `.ldr` and multi-model `.mpd`; unedited saves keep every entry byte-for-byte.
- Snap points (studs, anti-studs, pin and axle holes) come from LDraw geometry.
- Build steps, parts list, connectivity and collision warnings, PDF instructions.
- Studio-style toolbar (Select, Hinge, Move, Clone, Hide, Connect, Glue, Chain, Collision, Snap, Grid,
  Render, Stability, Instruction, Mosaic, Measure), view presets and orthographic view.
- Model tools: submodels, step tools and playback, colour replace / eyedropper, statistics.
- Right panel: Color Palette (paint bucket, eyedropper, colours by basic colour and by material,
  favourite colours, colours in the model), Selection, Step List (model chooser, search, steps
  open with their parts, drag parts onto another step, hide / delete / new step), Reference
  Images, Parts List and Warnings. Each section can be made taller or lower, folded, or detached
  into a window of its own and reattached.
- Instruction Maker page designer: pages holding several steps, step pictures, parts lists,
  submodel callouts and numbers moved and sized by hand, text, arrows and pictures, page setup;
  PDF and PNG pages follow the layout. Studio's own layouts (model.ins) open, and are saved back
  in the .io; unedited files stay byte-identical. Start in it with `--instructions`.
- **Play** workspace: drive the model about on an endless floor with W, A, S and D. The parts' weight, the grip of the
  tyres, the springs and the real strength of the motors decide how it goes; a *Power* slider makes the motors stronger.
  It shows the weight on each wheel, and says what is missing when a model can't drive. *Example Car* on the start page
  is a small car to try it with.
  Every motor and servo can have keys of its own: click its box and press a key, a mouse button or something on a game
  controller (Xbox, DualShock, DualSense and generic ones, by cable or Bluetooth), and choose its speed, its direction and
  what happens when you let go. The model keeps them.
  Put ramps, bumps, stairs, walls, cones, balls, loose bricks and other models of yours on the floor, or a whole
  playground at once: drag them where you want them, and the car climbs, hits, pushes and lifts them. Parts of the model
  that stand beside the car, such as a crate for a forklift, can be pushed and lifted too.
  You hear the motors, the tyres, bricks that crash and the lap clock; *Sound* switches that off, and so does M.
  *Render* makes a photo-real picture of the car as it stands, on its track, its course or the floor.
  *Track* lays a big kart track with a pit lane, escape roads, bumpy kerbs and five layouts, all of it built from parts.
  It has a lap clock and checkpoints, and the model keeps your best times. With *Parts can break off*, what is not held
  well falls off in a hard crash; R puts the car together again, and the model itself never changes. With *Realistic*,
  motors need a cable to a hub, a battery box or a board that runs, and cables can tear. Hold R (Triangle or
  Y on a controller) and the car goes back the way it came, faster and faster, with all that it pushed; let go, and it
  stands there on its wheels. With *Two players*, two people drive on a split screen, each with a car (the same one
  or a different model), a lap clock and
  keys or a controller of their own; F11 fills the whole screen. MCP: `play`.
- Welcome screen at start (new, open, two examples, recent files with pictures and part counts; it
  can be turned off), reference images in the building area (Model > Add Reference Image; kept in
  the .io), and split view (View > Add Viewport: up to three more views with their own cameras).
- Exports: PDF instructions, PNG renders, CSV parts list, BrickLink wanted list, OBJ, STL,
  Studio's Mosaic file (.mo).
- File > Import > 3D model: an OBJ or STL becomes a brick sculpture the way Studio's does
  (size, wall thickness, solid base, up axis, which bricks to merge into, colours from the
  OBJ's texture or materials or one colour per layer, a step per layer). MCP: `import_3d_model`.
- Help > Debug Info: version, branch, commit and the parts folders in use.
- Brick Creator: make bricks, plates, tiles and Technic blocks of any size, combine parts
  into one, and true mirror-image parts; they travel inside saved .io files. Decals: a PNG
  or JPEG on any face (the Decal tool), drawn as small squares in the picture's own colours so
  every LDraw program shows them. Exported parts also get Studio's connection and collider files.

## Install

Download **BrickCraft-Setup.exe** from the newest GitHub release, run it and press *Install*. Under
*Choose the folders and the parts library* you can pick where BrickCraft goes and which parts it uses:

- **Download the official LDraw library** (about 137 MB from library.ldraw.org, free under
  CC BY 4.0) into a folder you choose; BrickLink Studio is not needed.
- an LDraw library already on the computer, or
- BrickLink Studio's library, when Studio is installed (its connection and collision data
  then comes along; without Studio, connections are worked out from the parts' own shapes).

It adds Start menu and desktop shortcuts and an entry in Windows' installed apps (Uninstall asks
whether to delete the downloaded library too). Without a window:
`brickcraft --install <folder> [--library <folder>] [--download-library] [--custom-parts <folder>] [--portable]`,
or only the library: `brickcraft --download-library <folder>`.

## What's new in 7.15.0

- **Universal joints bend:** with *Connect*, click the free end of a joint that sits on an axle, then the next axle. The
  joint comes apart and bends to it, up to 45°, so a motor can drive a wheel that is not in line with it.
- **Joints in halves:** *Take Joint Apart* (also in the right-click menu) splits a whole joint. Loose halves snap to the
  cross, and *Hinge* turns one half while the cross follows.
- **Hinge turns about the connection:** a part that is connected to another turns about the place where it is held, and
  takes along what hangs only on it.
- **Motors without a load:** *Movement* names the motors that have nothing on their shaft instead of leaving them out.
- **For AI assistants:** `split_joint` takes a joint apart, `movement` lists `nothing_on_shaft`, and the connections of a
  submodel are listed in full.

## What's new in 7.14.0

- **Rack steering in *Movement* and *Play*:** a gear rack that slides between beams now works. A servo or motor with a
  gear pushes it along, and both wheels steer. *Build* no longer says that such a rack is not attached.
- **Power through a universal joint:** a wheel hub with a ball joint is driven by its axle and driver (32494), also
  while it steers or the suspension moves. Put the motor in line with the universal joint.
- **Smoother *Movement*:** the friction of pins no longer makes a servo jerk in a model with springs.

## What's new in 7.13.2

- **Suspensions in Movement and Play:** a shock absorber saved under an old LDraw number (such as 2909c01) stays on its
  axles, and old gears turn about their own middle. An arm's ball joint also holds when it is up to 3 LDU beside its cup,
  and the frame stands still while hub and arms move.

## What's new in 7.13.1

- **Dragging fixed:** drag an engine mount onto an engine that stands on the ground, and it goes underneath, the right
  way round. Before, it landed on the grid beside the engine. The same goes for other parts whose socket faces down.
- **Connect is easier:** for parts that plug into each other, such as an engine and its mount or a clutch and a
  gearbox, click one part and then the other, anywhere on them. You no longer have to find the mark.
- **Is a part joined upside down?** The same two clicks put it right. Then take off the beams that were pinned to it
  and pin them on again.

## What's new in 7.13.0

- **Disc brakes in *Play*:** a disc with its caliper slows the axle it sits on, also one that no motor turns. With discs on
  all four wheels a car stops much sooner. The parts are in RC bricks 1.2.0.
- **Bigger petrol engines:** a V8 sounds like a V8, and one clutch suits engines of any size.
- **RC bricks 1.2.0:** the TOYAN FS-V800G V8 with its mount, radiator and water hoses, disc brakes, and a much smaller
  steering servo and gearbox with more pin holes. Get it from *File > Import > Bundles of parts (.brick)…*; two example cars
  are on [its page](https://github.com/ikaros-ch/rc-bricks-bundle).
- **For AI assistants:** `play` tells how many brake discs a car has.

## What's new in 7.12.0

- **A Chain tool** (*Build > Chain*, or right-click a gear and *Chain from here…*): all gears and tread sprockets that a chain
  can run on are marked. Click two, and the chain or the track lies round them, with every link in its place. Click another
  gear to take it along, or the dot of one to leave it out. *Other side too* does the second track of a tank.

## What's new in 7.11.1

- **Rubber treads work:** the ones in a single piece (53992, 43903, 71965, 71372, 71735) snap onto their wheels as a tyre does.
  The wheels turn them in *Movement*, and in *Play* a tank drives on them. Each one keeps its shape, so the wheels have to stand
  as far apart as it is made for: put the tread down first and set the wheels in it.
- **Chains laid by hand may be a little off:** a small gap between two links no longer stops the whole chain.
- **Road wheels inside a track** no longer count as wheels that stand on the ground.
- **Fast cars no longer flip for no reason:** at 3 to 5 times power a car could jump, lose its top speed or push straight on
  instead of turning. The weight now moves from side to side and from front to rear as it should, and a differential
  that is built a little off its axle stays open. A tall, light car can still fall over in a fast bend.
- **For AI assistants:** `chain_round` tells how to put on a rubber tread.

## What's new in 7.11.0

- **A clutch for petrol engines in *Play*:** hold Q, or B or circle on a controller, and the engine revs freely; let go, and it
  grips all at once. In a bend that kicks the tail out. With the brake held too, the rear wheels lock: that starts a drift even
  at top speed. Both can be changed under *Controls*.
- **RC bricks 1.1.0:** a two-storey rack and a small tray make cars on liftarms shorter, and a
  [guide with pictures](https://github.com/ikaros-ch/rc-bricks-bundle/blob/main/GUIDE.md) shows how to connect the engine.
- **Fixed:** laying a cable could fail with an error in larger models.
- **For AI assistants:** `play` can hold the clutch.

## What's new in 7.10.0

- **Petrol engines in *Play*:** press E, or press in the left stick, to start one. It idles, the clutch grips when it revs up,
  its strength changes with the revs, and you hear it. In *Play* and *Movement* its flywheel, fan and belts turn.
- **RC bricks**, a new [bundle](BUNDLES.md) for it: the TOYAN FS-L200GC two-cylinder engine with mounts for bricks and for
  liftarms, clutch, gearbox, steering servo, tank, ignition and battery. With *Realistic* on, it only runs when everything is
  connected. Get it from *File > Import > Bundles of parts (.brick)…*; two example cars are on [its page](https://github.com/ikaros-ch/rc-bricks-bundle).
- **Cables weigh what they should:** in *Play* a long cable could weigh over 100 g, now it is a few grams.
- **For AI assistants:** `play` can start and stop the engine and tells its revs, and how much weight is on the left and right wheels.

## What's new in 7.9.0

- **Point at a tyre or a motor** and wait a moment, in your model, in the parts palette or in *Play*. A tyre tells its tread, its
  width and how well it grips on every ground; a motor tells its speed (rpm), torque (N cm) and power (W). In *Play* the numbers
  are what it does right now.
- **Gear Ratios shows torque:** with a motor in the train you see the torque on every gear, and the speed and torque that reach the
  wheels, as if nothing were lost to friction. A motor that nobody has measured yet says that its numbers are a guess.
- **For AI assistants:** a new tool `part_numbers` tells what a motor or a tyre can do; `gear_ratios` and `play` tell the speed,
  torque and power of the motors.

## What's new in 7.8.0

- **Tyre width counts towards grip:** in *Play*, a wide tyre holds a little better than a narrow one on a road, and much better
  on sand, on snow and in mud. The weight on it counts too: a heavy car on thin tyres digs in where the ground is soft.
- **The panel says more about your tyres:** how wide they tread and, when you point at them, how well they hold on every ground
  right now, and whether they are narrow or wide for the weight they carry.
- **For AI assistants:** `play` tells the width of each kind of tyre, what each carries and how well it grips.

## What's new in 7.7.1

- **The playground's mountain road has wider hairpins:** in 7.7.0 the second one was too tight for a car like the example car,
  which ran off the road there. Now it drives up to the summit.
- **The ring road is clear:** a stand with spectators reached onto its edge.

## What's new in 7.7.0

- **Demolition derby:** a new place in *Play* (*More places*). Six LEGO cars with drivers ram you and each other as soon as
  you drive in. Hard hits cost them bumpers, bonnet and roof, until they fall into their bricks; their sides and their rear
  hold the least. When all are out, the next round begins. Two players can drive in it together.
- **A much larger playground:** three and a half times as large. Round the old one there is now a mountain with a winding road
  and an ice slide, big jumps, a half-pipe, a crater, stairs, rocks, moguls, ditches, a village to wreck, a brick cannon and
  a free fall.
- **Tyres grip by their tread:** smooth tyres hold best on a road, tyres with deep, open grooves hold best on grass, sand and
  mud. The panel in *Play* says what your tyres are good for.
- **Ambient occlusion in Render:** corners and gaps between parts are darker, so that each part stands out. *Shade in corners*
  under the light settings makes it stronger, weaker or turns it off.
- **Loose bricks no longer shoot off:** in a heap of bricks, one that was just pushed could fly away far too fast. Heaps of
  bricks also need much less computing.
- **For AI assistants:** `make_playground` has the example `derby` and builds arenas with `rivals`, `play` tells where each rival
  is and how much it still holds, and what the tyres are good for. `render_view` has `ambient_occlusion`.

## What's new in 7.6.3

- **Motors as fast and strong as the real ones:** in *Play*, the three SPIKE motors, the E-motor, the train motor and the
  buggy motor, whose two holes turn at different speeds, now have the numbers that LEGO gives or that others measured.
  Stud.io's Geekservo has those of the grey servo, and those of the red motor where it drives wheels. A bundle can say how
  fast and strong its own motors are ([how](docs/bundles.md)).
- **A differential lets its sides turn at their own speed:** where its axles didn't lead straight to a wheel, such as with
  gears or joints in between, it worked like one axle in *Play*. Now the side that turns more easily turns more, and the
  other gets no more strength than that one: with a wheel in the air that wheel spins and the car stays, and with a wheel
  that is locked the other turns twice as fast.
- **A model comes into another as a submodel:** *File > Import > Model as a submodel…*, or *Submodel from a file…* on the
  *Steps* tab. It keeps its building steps, its own submodels and its cables, stands beside your model and is selected.
  *Model as loose parts…* is there too.
- **Two players with different cars:** *Two players* now asks what player 2 drives: the same car, the example car or any
  model file. Each car has its own keys, and the file of the second one isn't changed. If your model is *Realistic* and the
  second car has no battery, that car drives without cables.
- **The circuit starts beside the pits:** the start line of the timed track is on the straight at the garages.
- **New parts in old models:** a model saves a copy of the custom parts in it, so an old one kept showing the old micro:bit.
  Now it shows the parts of the bundle that you have installed.
- **Without Stud.io, parts under an old number connect:** LDraw gives some parts a new number, such as the 24 tooth gear 3648,
  now 3648b. Under the old number its axle hole was missing, so a car with it didn't drive.

## What's new in 7.6.2

- **Two motors on the same gears drive a car:** in *Play* the car went, but the panel said that no motor turns a wheel. It now
  sees that both drive.
- **The parts are in order in every palette:** under each heading by name and size (a beam with 3 holes, 5, 7, then 11), the
  plain ones first, then the printed ones. *Custom* in the Main palette opens into the palettes of a bundle, such as its boards
  and its sensors.

## What's new in 7.6.1

- **Gears snap into differentials:** small gears go into every LEGO differential, turned the right way, and the big gear
  goes onto the open one (65414). A differential that you build this way turns in *Movement* and *Play*.
- **Gear Ratios finds more gears:** it now knows bevel gears, chains, gearboxes and differentials. In a model with only a
  differential it used to say that there are no gears.
- **No more red where nothing overlaps:** the end of a pin in the open middle of a frame, or a stud beside a hollow part, was
  said to push into it. Real overlaps are still shown.
- **Three more parts without Stud.io:** 57029c01, 62821b and 65151c01 were missing in models and palettes.

## What's new in 7.6.0

- **Two players in Play:** press *Two players* and the screen is split, with a car for each of you in the same place. The cars
  push each other and the same things, and each has a lap clock, a way back and a camera of its own. One drives with W, A, S
  and D, the other with the arrow keys, or each with a controller.
- **Full screen in Play:** F11, or the *Full screen* button. F11 or Esc brings the window back.
- **No more hitch when you let go of a part:** in a model with cables the window stood still for a moment while they found
  their new way. They now do that beside your work.
- **For AI assistants:** `play` drives both cars at once, with `players` and `second`.

## What's new in 7.5.0

- **Gearboxes change gear:** build your own with driving rings, joiners and clutch gears. The ring slides on its joiner, takes
  along the gear that it is pushed into, and stands free in between. Push it with a lever, a fork or a rotary catch, by hand
  or with a servo, in *Movement* and in *Play*.
- **One press, one gear:** while driving, each press of the servo's key goes one gear on. The panel shows which gear is in, and
  Play says so when the car stands out of gear. *R* and going back in time keep the right gear.
- **The 3D view turns smoothly:** turning a large model stuttered, because all of it was drawn up anew for every tiny turn. Now
  it is about ten times as fast, and dragging a part is faster too.
- **For AI assistants:** `movement` and `play` tell which gear each driving ring is in, and at which angles a servo changes gear.

## What's new in 7.4.0

- **Realistic:** a new switch in *Play* and *Movement*. With it, a motor only runs with a cable to a hub, a battery box or a
  board that has power, and Nezha, Wukong, TPBot and Cutebot boards only with a micro:bit or CLUE in their slot. If a crash knocks
  that out, the motors stop. Cables tear when they are hit hard or pulled too far. The panel says what each motor is missing,
  and the model keeps the setting. (The boards need version 1.5.6 of the Robotic bricks bundle.)
- **Chains, bike chains and tracks work:** they turn their gears, go round, and carry a tank or a bicycle in *Movement* and
  *Play*. Select the gears and choose *Chain round Gears*, and BrickCraft lays all the links.
- **Everything beside the road breaks:** barriers, signs, lamps and the rest of the track, the off-road course and the
  playground fall apart into their bricks when a car hits them, and that can cost the car parts too. Rewind puts it all back.
- **The playground is a map of its own** like *Track* and *Off-road*: docks, shelves and pallets for forklifts, slopes, logs, ice,
  mud, a slalom, a football pitch and walls to crash through.
- **A stress test map** (*More places*): a cannon that shoots bricks, a lift for a free fall, a press, scales, a shaker, a moose
  test and a road for testing springs. Boards beside the machines show what they measured.
- **The sky can be changed:** daylight (the usual one now), sunset, clouds, night or plain. Lamps, letters and glowing bricks
  shine, also in *Render*.
- **More to see:** spectators on scaffoldings and large trees behind the barriers of the track, larger trees off-road, and
  tyres that spin or slide leave marks.
- **Steering wheels:** choose how many degrees you turn a wheel such as the G27 to steer all the way. It was far too much
  before; now it is 90 to each side.
- **Rumble:** a controller or wheel shakes when the car crashes or lands hard.
- **Keys for exact angles:** give a servo keys such as "1 turns it to 45°", as many as you like. (A driving ring
  between two clutch gears doesn't take them along yet, so such a gearbox doesn't change gear in BrickCraft.)
- **Rewind goes back in real time:** it used to skip the time in which the car was slow or stuck, and so went back too far. It
  now goes back through a crash as well, and the lap clock with it.
- **For AI assistants:** `play` has `realistic`, `sky`, `turn_to` and `visit`, `movement` tells which motors have no power, and
  `chain_round` lays a chain.

## What's new in 7.3.0

- **Rewind in Play:** hold R, or Triangle or Y on a controller, and the car goes back the way it came, faster the
  longer you hold it, through up to two minutes of driving. Let go, and it stands there on its wheels, whole. A short
  press still puts it on its wheels where it is.
- **A crash is undone too:** parts that broke off are on the car again, and the things it pushed go back with it. What
  you moved by hand stays where you put it. On a track the lap clock runs on, so going back is no way to a better
  time.
- **For AI assistants:** the `play` tool has `rewind`, in seconds of driving.

## What's new in 7.2.0

- **Sound in Play:** the motors whine as fast and as hard as they work, the tyres roll, squeal when they slide and crunch on
  sand, and bricks clatter when something crashes. Bells tell the start of a lap, its end and a new best time. *Sound* and its
  volume are next to *Power*; M switches it off and on. BrickCraft makes all of it itself while you drive.
- **Render in Play:** the *Render* button makes a photo-real picture of the car as it stands, on the track, the off-road course,
  a showroom or the floor, with everything that lies there.
- **Things on the track are solid:** in 7.1.0 and 7.1.1, a car drove through whatever you had just put on the kart track or
  the off-road course, until you went back to the start. Now it hits them right away.
- **For AI assistants:** the `play` tool can make these pictures too, and save the sound of a drive as a WAV file.

## What's new in 7.1.1

- **Paste text from other programs:** up to 7.1.0, BrickCraft could only paste what was copied in BrickCraft itself. Ctrl+V now
  works in every text box, in the *AI Assistant Chat* for one, and text copied in BrickCraft can be pasted elsewhere. The
  chat's message box also has a menu with *Cut*, *Copy* and *Paste* on the right mouse button.
- **A brick that turns with the view** replaces the X, Y and Z axes at the top right of the 3D view. The names of the sides are
  printed on it, and a click on a side, the studs or the underside looks from there. Drag it to turn the view.

## What's new in 7.1.0

- **Controllers no longer stay silent:** in 7.0.0 Xbox, DualShock, DualSense and generic controllers did nothing on
  computers where Windows' *GameInput* service is off. BrickCraft doesn't need that service any more.
- **Sticks, triggers and the mouse by degrees:** choose a stick, a trigger or the mouse for any motor or servo. Half
  pushed is half the power, and a servo turns as far as the stick is moved.
- **Through the eyes of the minifig:** if a minifig sits in the car, the camera *As the minifig sees it* shows what it sees.
- **Sharp to the horizon:** far parts of the floor and the track are no longer blurred, and you see farther.
- **An off-road course** with real hills, all of LEGO plates: a mountain, washboard, mud, a ford, logs, moguls and a jump, with a
  lap clock and three sizes. Mud and water are slippery, sand is loose.
- **More places:** a showroom for any model, places from a file, and the ones you keep.
- **The track lies on an empty floor:** *Track* and *Off-road* clear away the ramps and loose things that were there. *Undo*
  brings them back.
- **Things turn the right way:** in 7.0.0, turning something on the floor to the right turned it to the left.
- **For AI assistants:** ask the *AI Assistant Chat*, or an assistant connected over MCP, for a playground or a showroom, for
  example "make me a volcano to drive on". It builds it, looks at it, drives through it and saves it under *More places*
  (`make_playground` and `playground_guide`; `skills/brickcraft-playgrounds` is the same as a skill for Claude).

## What's new in 7.0.0

- **Play:** a new workspace where you drive your model. W, A, S and D or the arrows drive every car with real motors. The
  weight of the parts, the grip of the tyres, the springs and the real strength of each motor decide how it goes, and a
  *Power* slider makes the motors up to five times as strong. You see the weight on each wheel, and what is missing when a
  model can't drive.
- **Your own controls:** give each motor and servo a key, a mouse button or something on a game controller: Xbox,
  DualShock, DualSense or a generic one. The model keeps them.
- **Ramps and loose bricks:** put ramps, bumps, stairs, walls, cones, balls, bricks and other models of yours on the floor.
  The car climbs, hits, pushes and lifts them.
- **A kart track** built from parts, with a pit lane, five layouts, three sizes, a lap clock and your best times.
- **Parts can break off** in a hard crash, if you switch that on. R puts the car together again, and your model never
  changes.
- **An example car** on the start page and in the *Help* menu, to drive right away.
- **Springs and more in Movement:** shock absorbers squeeze and stretch, differentials share the turning between their two
  axles, universal joints bend, and racks slide, such as a forklift's. Pull at a part with the mouse, or put weight on the
  wheels.
- **Geekservos:** what sits in either side of the red, grey and green ones turns together.
- **Parts sit where Stud.io has them:** about 200 parts that Stud.io keeps in another place than the LDraw library were
  shifted or turned in models from Stud.io.
- **Nothing is lost by accident:** *New*, *Open* and the examples ask first when your model has changes that aren't saved.
- **Easier start and downloads:** the first start lists the parts in seconds, a bundle shows how much of it has come, and
  updates over a slow line are no longer cut off after two minutes.
- **For AI assistants (MCP):** `play` drives the model, puts things on the floor and takes pictures.

TPBot and Cutebot Pro drive too, with version 1.5.4 of the Robotic bricks bundle.

## What's new in 6.2.0

- **Movement stops at other parts:** what moves now stops where another part is in its way, and a servo turns back
  there. Untick *Stop at other parts* in the Movement bar to let parts go through each other as before.
- **How far a servo can turn:** beside its *from* and *to* you now see the angles between which nothing is in its way,
  such as *free from 51° to 208°*. Hold the mouse over them to see which part stops it. They turn orange when you ask
  for more than that.
- **The grey Geekservo counts from 0° to 360°**, as in its programs. The model as you built it is 180°. (In the Robotic
  bricks bundle this needs version 1.5.2.)
- **Parts from newer Stud.io files are whole:** some custom parts inside `.io` files, and about 1,800 of Stud.io's own,
  showed only their edges. Now their surfaces are there too.
- **For AI assistants (MCP):** `movement` lists the motors and servos and how far each can turn.
- **On the web:** the [3D viewer](https://ikaros-ch.github.io/brickcraft/viewer.html) opens a `.io` file in the browser,
  also on a phone or tablet, with its instruction pages and every step in 3D.

## What's new in 6.1.0

- **A better right bar:** the colours are sorted by basic colour (reds, yellows, blues and so on) and then by what they
  are made of (transparent, metallic, rubber and so on), and in a wide bar they use the whole width. Drag the line
  between two sections to make them taller or lower. The steps are open and take less room. Right-click a section and
  choose *Detach* to make it a window of its own; *Reattach* or closing that window puts it back.
- **Pins, axles, beams, gears and wheels turn by themselves** to go in where you point. Then *R* turns a beam on its pin
  and *T* tips it over, and it stays on the pin. An axle goes on through a beam into the motor behind it, and what you
  put on the axle goes up against its neighbour.
- **Servos turn from one angle to another:** in *Movement* set *from* and *to*, such as from -90° to 0°. Set both the
  same and the servo stays at that angle.
- **Cables:** while you lay a cable with plugs, the free sockets out of sight show faintly too, so that you see where to
  turn the view.
- **Tools in hands:** drag a broom or a sword to a minifig's hand and it goes in where you hold it. Single minifig legs
  stand on studs without Stud.io too, and hair and hats have only their right place on the head.
- **Overlaps:** a door turned through its frame and a beam pushed into the one beside it on the same axle are noticed.
  Checking a model with a big, detailed part such as a robot is about 20 times faster.
- **Settings are safe** when several BrickCraft windows save them at the same moment. Before, they could be lost.
- **Setup is simpler:** press *Install*. The folders are there for those who want to choose them.

## What's new in 6.0.2

- **Glue** (Build > Transform, or the right-click menu): click two parts and they stay together, also where nothing
  connects them. Move, turn or connect one and the other comes along; they count as connected, and in *Movement* they
  turn as one. Each keeps its own colour and can be deleted by itself. *Unglue* lets them go. It is saved in the model.
- **Dragging:** several parts dragged by one that isn't the lowest no longer sink into the ground. A part held in front
  of another stands beside it instead of inside it, or on top where it is smooth, and nothing jumps in below a part
  that lies on the ground. The 3D view stays still when you click a part.
- **Tyres and bars:** with Stud.io's parts library more tyres go on their rims, such as those of the 14 x 18 wheel. A
  bar goes into either end of a deep hole.
- **Much more connects without Stud.io:** with LDraw's free parts library, studs now go into the underside of nearly
  every brick and plate, bars into holes and clips, balls into sockets and wheels onto their pins. Minifigs and
  mini-dolls go together, and doors, windows, shutters and panes go into their frames. *Connect* keeps a door or a head
  the way up you hold it, and swings a door round to the side where there is room.
- **Minifig heads** go down onto the shoulders, also with Stud.io's parts; they used to float a little above them. A
  closed door is no overlap with its frame any more.
- **Fewer false overlaps:** a brick that ends right at a step in the part below, such as beside the studs of a WeDo
  motor, isn't red any more.
- **Search:** the part of exactly that name comes first ("minifig hand"). In a narrow window the hints of the *Flexible*,
  *Connect* and *Measure* tools are shown in full.

## What's new in 6.0.1

- **Tyres stay on their wheels:** a tyre snaps onto a rim of its size, however you hold it, by dragging or with
  *Connect*. In *Movement* it turns with its wheel. A wheel can now be turned by hand in a model without a motor too.
- **Boards go onto screws:** a sensor, a board or a beam turns by itself to fit on a screw, also when the screw is in a
  beam already, and picks a side where there is room. Drag a board with its screw in it to a beam and the two go in
  together. A screw goes in from the side you see, up to its head.
- **More connects without Stud.io:** with LDraw's free parts library, clips, bars, hinges, turntables, ball joints,
  tiles, jumper plates and minifig hands now connect too. That takes away many false warnings, and bricks pushed into
  each other are noticed.
- **Bricks sit flush:** bricks that touch are drawn touching; before, there was a thin gap between them. *Seams Between
  Bricks* tells them apart by a slightly lighter or darker shade. Photo-real renders keep a thin line.
- **The command search does what you choose:** click a result or press Enter. Before, nothing happened. It also finds the
  tools and switches of the ribbon, such as *Movement*.
- **Narrow windows:** an arrow at the end of the ribbon shows that there is more, and the mouse wheel moves it. *Zoom to
  Fit* and opening a model show all of it.

## What's new in 6.0.0

- **Movement** (Build > Analyze): press *Play* and the motors turn everything they are connected to: axles, gears,
  worms, racks, wheels, cranks, rods and claws. Every motor has its own switch, speed and direction, and can turn round
  and round or to and fro. No motor? Click a gear, a wheel or an axle to turn it by hand. A motor whose parts are locked
  says so. The model itself doesn't change.
  Gearboxes change gear: a driving ring turns with its joiner, slides, and takes along the clutch gear it is pushed
  into. Push its lever with the mouse or let a servo do it; the bar shows at which angles the servo changes gear.
- **Studs go into pin holes:** a beam, a Technic brick or a sensor sits with its pin holes on studs, as with real bricks.
  Drag it there, or click a stud and a hole with *Connect*. A hole or a stud that is taken stays taken.
- **Screws, washers and nuts:** a screw goes through a screw hole or a pin hole up to its head; a washer or a nut slides
  onto it, up to the head or to what is there already. Select a sensor with its screw and washer to put them on a beam
  in one piece. The Octopus modules of the Robotic bricks bundle (1.5.0 or newer) are made for it.
- **For Stud.io:** the clips, bars, screws and screw holes of custom parts keep their connections in a model saved as
  `.io`. Before, Stud.io couldn't read them there.
- **Cables find a clear way:** a cable, hose or string (Build > Make > Flexible) goes round the parts between its two
  ends. If there is no clear way, the status line names what it goes through. Put a part in its way and it moves aside.
  Tick *Falls to the ground* and it hangs down and lies on the ground, still connected. *Lay again* does this for the
  cables a model already has: the selected ones, or all of them.
- **Render with cables on the ground:** *Cables fall to the ground* in the Render window does it for the picture only.
- **The workplane fits the build:** the grid grows and shrinks with the model. *Right-click > Drop to Workplane* lets the
  selected parts fall onto it, as one piece.
- **Esc** ends the current tool and goes back to *Select*. The next Esc drops the selection.
- **Bundles stay up to date:** *Help > Check for Updates* finds newer versions of your bundles too and installs them, one
  by one or all together. When you open a `.brick` file and GitHub has a newer version of it, you get the newer one.
- **The WeDo 2.0 hub and ball-joint brick** show without Stud.io too.

## What's new in 5.4.2

- **Submodels and balls connect:** a group of parts (a submodel) now snaps by the pins and holes of its parts when you drag it. Before, it never did. A ball goes into its socket however it is turned.
- **Dragging takes the part you press on:** before, a quick drag could miss a thin part such as the micro:bit, or take a big part in front because of the box around it.
- **New connection marks:** the *Connect* and *Flexible* tools show each snap type with its own shape and colour instead of a dot. A filled mark goes into the hollow one of its colour. The free ones you can see stand out; used and hidden ones appear faintly near the mouse. After your first click only what fits is left, and a pin goes in from the side you click.
- **What is taken stays taken:** a part goes on the free half of a pin or into the free hole beside it, not where another part already sits.
- **Pins and axles keep to where they fit:** an upright pin no longer goes through the top of a brick, and a pin only goes into an axle hole that has a round opening in front of it. An axle stops where the hole ends or gets too narrow (18948, 32054, 66727, 18976). The axle holes of some 25 parts, such as 10152 and 99386, are no longer taken for axles. A pin fits anywhere in the slot of the bent beam 32009.
- **Corrected custom parts reach your saved models:** a model keeps a copy of its custom parts' connections. When the same part is installed on your computer, the installed connections now count, and saving the model updates its copy.

## What's new in 5.4.1

- **Pins and axles stop where they should:** a pin goes in up to its collar, and pins and axles stop at the closed end of a hole. Before, they went through the back wall of the holes in the WeDo 2.0 hub and motor, and on ordinary beams many pins sat too deep or not deep enough. This holds for dragging, the Connect tool and AI assistants. Pins in the models you already have stay where they are: take one out and put it in again to correct it. In 18948 and 10152 an axle still doesn't stop where it should.
- **Far fewer false pin holes:** before, a pin or a bar could also go in between the holes of bent beams (32348, 6629, 32271), of the 1x2 tile with two holes (32530) and of connector 2393, on the side of ribbed hoses, on solid pegs and rings, and into axle holes. On some pegs and in some axle holes a pin still can. The *Stability Test* no longer counts joints that aren't there, so for the same model it can show a few more warnings and cautions than before.
- **Parts find the snap point that fits:** when the nearest one can't take the part the way you hold it, the next nearest counts. Before, the part fell to the floor there, sometimes inside another part.

## What's new in 5.4.0

- **Lights that switch one by one:** the LED of a hub or board lights up on its own now, not only the whole part. Select a part: *Lights* in the side panel lists the ones it has. Tick one, then choose its colour and brightness. They show in the building view and in pictures, and in a photo render they light up what is around them. Parts that have them: the WeDo 2.0, SPIKE and Boost hubs, the EV3 brick, the Power Functions lights, the light bricks, and the colour, light and distance sensors.
- **Your own lights on any part:** press *Add a light to a part…* in the side panel and click the spot that should light up. Every copy of that part then has the light, in every model. For parts you design yourself, the Brick Creator has a *Light spot* tool. AI assistants have the tools `part_lamp`, `set_light` and `creator_add_lamp` ([docs/bundles.md](docs/bundles.md#your-own-lights-without-a-bundle)).
- **Displays to draw on:** a part with more than 8 lights shows them as a picture in the side panel. Choose a colour and draw with the mouse; start on a dot that is lit to switch dots off.
- **Less grain around lit parts in photo renders.** A render with something lit takes about twice as long as before for the same number of samples; one without takes as long as before.
- **Bundles bring palettes:** a `.brick` file can have palettes in it, such as the parts of a kit with their colours and how many there are. Installing the bundle puts them in the palette dropdown, removing it takes them away. To put your own in a bundle, tick them in *File > Import > Bundles of parts (.brick)…* before you press *Make a .brick file…* ([docs/bundles.md](docs/bundles.md)).

New in the Robotic bricks bundle:

- **Lights:** those of the Nezha V1, Nezha Pro and Wukong boards, the LED modules, the LED ring and the OLED screen. On the micro:bit, the 4-digit display and the 8x16 matrix you draw dot by dot.
- **Palettes:** one with the ELECFREAKS electronics and one each for the Nezha 48 in 1, Nezha V2, Nezha Pro Space Science and Wukong 32 in 1 kits.

## What's new in 5.3.0

- **Bundles of parts:** a `.brick` file adds a set of parts with their English names, sockets, colours and cables; the palette lists and finds them by those names. Double-click one, drop it on the window, or choose from the list in *File > Import > Bundles of parts (.brick)…*, where you can also update, remove and make them. [BUNDLES.md](BUNDLES.md) lists the ones there are, and [docs/bundles.md](docs/bundles.md) says how to make your own.
- **The ELECFREAKS parts are a bundle now:** the RJ11, servo, motor, 3-pin and 4-pin cables, the sockets they go into, the micro:bit slots and the parts' English names are no longer built into BrickCraft. Install [Robotic bricks](https://github.com/ikaros-ch/robotic-bricks-bundle) once to have them all, parts included. Without it, cables already in your models still show, but don't bend again when you move a part.
- **Your own cables, hoses and sockets:** *Flexible > My own…* makes a cable or hose with your colours, sizes and plugs (any part can be a plug), and puts sockets for it on any part with a click. AI assistants have the tools `flexible_kind` and `cable_socket` for it.
- **Custom parts in `.io` files keep their snap points in Stud.io:** Stud.io reads a custom part's connection file in one format in its custom parts folder and in another inside a model. BrickCraft now writes the right one for the model. A model that an older BrickCraft saved is put right the next time you change and save it.
- **The WeDo 2.0 hub is no longer a plain box:** Stud.io calls the hub 19071c01 and the ball-joint brick 57909b, and LDraw's own parts library has them only as 19071 and 57909. With that library BrickCraft now takes Stud.io's numbers from Stud.io, if it is installed.

New in the Robotic bricks bundle since 5.2.0:

- **micro:bit slots:** the micro:bit pushes into the ELECFREAKS Nezha V1, Nezha Pro, Wukong, Cutebot Pro and TPBot: drag it near the slot and it turns to go in the right way round. An OLED display's four pins go into the I2C header of the Wukong or the Cutebot Pro the same way.
- **3-pin and 4-pin cables:** *Flexible > 3-pin cable* runs yellow, red and black wires between two 3-pin ports, such as a sensor's and the Wukong's sensor pins. *4-pin cable* runs black, red, yellow and white I2C wires from an OLED display to the I2C header of the Wukong or the Cutebot Pro. Each wire ends at its own pin.
- **More ports:** servo cables also fit S0-S7 on the Wukong and 1-4 on the TPBot, motor cables M1-M2 on the Wukong, and RJ11 cables the TPBot's sockets.

## What's new in 5.2.0

- **LEGO cables:** *Flexible > EV3 cable*, *WeDo 2.0 / SPIKE cable* and *Power Functions cable* run a cable with LEGO's own plug between two dots: from a motor or sensor to a hub, EV3 brick, receiver or battery box. They have the real cable's colour and bend again when a part they plug into moves. Power Functions plugs stack: click the dot on a plug that is already there. NXT, BOOST, Powered Up and Control+ parts have their sockets too.

## What's new in 5.1.1

- **RJ11 cables:** the ELECFREAKS Nezha board has its 7 RJ11 sockets and the other ELECFREAKS modules, the Nezha Pro board and its smart motor have theirs. *Flexible > RJ11 cable* (or the cable in a palette) runs a flat cable with plugs between two sockets; when a module moves, its cable bends with it.
- **Servo and motor cables:** *Flexible > Servo cable* runs a servo's brown, red and yellow wires to a port S1-S4 on the Nezha board, *Motor cable* a DC motor's red and black wires to M1-M4, each with its own plug.
- **Pictures on custom parts:** the pictures Studio's PartDesigner puts on a custom part now show, so the Nezha board has its blue and red labels, gold motor sockets and coloured servo pins. Its contacts, pins and power light are coloured too.
- **Cables in LDraw files:** cables, hoses, strings, bands and custom parts are saved inside `.ldr` and `.mpd` files too, as parts after the model, so they are still there when the file is opened again or on another computer.
- **Custom parts from Stud.io's folder travel with the model:** `.io`, `.ldr` and `.mpd` files now hold the ones the model uses, with their snap points. Detailed parts make the file larger.
- **Axis ball:** the ball at the top right of the 3D view now has both ends of every axis. Click an end to look along it, click it again to look from the other side, or drag anywhere on the ball to turn the view.

## What's new in 5.1.0

- **Open in Brick Creator:** right-click a part and choose *Open in Brick Creator* to edit it there. Custom parts keep their own connections. Exporting saves a new part; the original is untouched.
- **3D Print** (Brick Creator, Parts group): turns detailed shapes into a solid printable block of the same size, with every stud, pin hole, axle hole, pin, clip and handle rebuilt in place. Holes keep their real depth: half-depth holes stay blind, and two halves that meet become one hole straight through. Decals are removed.
- **ELECFREAKS parts:** custom parts with Chinese names show an English name (original in brackets). The micro:bit plugs into the Nezha expansion board's slot. TPBot gets its 8 studs and the 10 pin holes on its sides.
- **Collision fix:** a custom part's collision box that reached over its studs is trimmed, so bricks set on the studs don't show as overlapping.
- **Brick Creator:** Technic holes take a stud at each open end, a new *Solid* bottom closes a part underneath, and odd-width bricks (3, 5 studs) come out the right size.
- Also includes 5.0.8 (never published on its own): faster instruction export on the graphics card, and very big models draw on the graphics card again.

## What's new in 5.0.8

- **Faster instruction export:** step and part pictures are drawn on the graphics card (software when there is none). The Medieval House's pages export in about half the time: PNG pages 10.6 s to 5.6 s, PDF 13.5 s to 7.3 s.
- **Big models draw on the graphics card again:** the 3D model is sent to the card in pieces under its size limit, so models of thousands of parts no longer fail and fall back to slow drawing.

## What's new in 5.0.7

- **A test suite for the Brick Creator** (`tests/creator.rs`): ten end-to-end tests that design pieces with every feature, export and place them, join real parts to them, and save and reopen them as .part and .io files. They run with `cargo test`.
- **Holes in Brick Creator parts** are connections as deep as the hole, so a pin can go all the way through.
- **The model check reports a sideways stud pushing into a part** when nothing there takes it.

## What's new in 5.0.6

**Brick Creator fixes**, found by test agents that designed pieces with every feature and used them in real .io models:
- Studs on a side or bottom face stick out of that face, so a brick sits against them.
- Clips, handles and bar holes are real connections: bars clip in and slide through, clips clip onto handles.
- *Long* accessories are 2 studs long, and *through* holes go right through. Blind holes are open at one end only.
- A part placed on studs covers them, and the same stud can't be added twice.
- Drawn bricks can have regular, hollow or no studs.
- Exported pieces take the colour they're placed in, stay on the stud grid when something overhangs, and get no stray anti-studs under side handles.
- Single tubes, posts, teeth and bases are drawn where they're put.
- Studs take their brick's colour.
- For AI assistants: clearer descriptions of every Brick Creator tool.

## What's new in 5.0.5

- **Flexible parts** (Build > Make > Flexible): click two connectors to run a cable, a ribbed hose, a string or a rubber band between them. Cables sag with a Slack slider; bands wrap round two axles or pulleys. They are saved inside the .io file.
- **Gears:** a Gears heading in the parts palette, and **Gear Ratios** (Build > Analyze): each gear train in its own colour (bevel gears, chains, gearboxes and differentials too), spinning arrows showing which way and how fast every gear turns, the ratio on every meshing pair, and each train's overall ratio. With a motor in the train it also shows the torque on every gear, and the speed and torque that reach the wheels (as if nothing were lost to friction).
- **Chains, tracks and rubber treads:** the *Chain* tool lays a chain round the gears that you click, or a track round tread sprockets. Rubber treads snap onto their wheels. All go round in *Movement* and carry a tank or a bicycle in *Play*.
- **Point at a tyre or a motor** and wait a moment, in the model, in the parts palette or in *Play*: a tyre tells its tread, its width and how well it grips on every ground, a motor its speed (rpm), torque (N cm) and power (W). In *Play* the numbers are what it does right now.
- **The model check warns when gears don't mesh** (too close and jamming, or too far apart).
- **Render: Fall to the ground** drops the model onto the floor and tips it over until it rests the way it would really land.
- **Instructions:**
  - *Highlight new parts* (page setup) draws earlier steps paler.
  - Text boxes wrap.
  - Part names in the parts list are readable.
  - Zooming a step's picture keeps the new parts in view.
- **For AI assistants (MCP):** `add_flexible`, `gear_ratios`, `fall_to_ground`, and clearer messages when a part isn't connected.

## What's new in 5.0.4

- **New render surroundings** (File > Render Image > Surroundings):
  - **Infinite Studs:** an endless studded plate to the horizon, in any colour.
  - **Technic Floor:** an endless floor with pin holes, in any colour.
  - **Forest (Day / Night):** a dense forest of LEGO tree parts on a green plate. Night has moonlight, stars and fireflies.
  - **Absolute Dark:** no light at all; only parts that give off light (right-click > Emit Light) are seen.
- **More realistic outdoor light:** the Daylight sky is deep blue overhead and hazy at the horizon, with the sun and its glow in the sky; a new **Night** lighting has a cool moon and a starry sky.
- AI assistants can use all of these through `render_view` (`surroundings`, `surroundings_color`, `lighting`).

## What's new in 5.0.3

- **A new example model:** the Medieval House (420 parts, 26 steps) opens at start and from Start > Medieval House and Help > Open Example Model.
- **For AI assistants (MCP):** the instructions guide now follows how LEGO Education's own WeDo 2.0 instructions are made (few parts per step, one step per page, sub-assemblies built apart and joined with an arrow, a steady camera, wheels and cables last) and gives a safe way to put parts into steps. A size guide for a named part uses that part's own colour.

## What's new in 5.0.2

- **Start page** like a modern CAD program's: New, Open, the example and your recent models with their pictures, and File commands down the side.
- **One top bar:** BrickCraft's own bar is the window's title bar, with minimise, maximise and close. The window remembers being maximised, and the grid size is remembered too.
- **Building by hand, fixed after a hands-on test:**
  - Ctrl+C, Ctrl+X and Ctrl+V work in the 3D view (and copied parts go on the clipboard as LDraw lines).
  - Parts no longer sink into the floor while you place them, and line up on the brick grid next to wheels or pins that hang below.
  - A part goes on top of what you point at, not under it.
  - Gears and wheels slide along an axle to where you point, not only to its end.
  - The colour list stays open while you search it, and starts empty next time.
  - The parts search is fast, and puts the exact part number and the whole phrase ("brick 2 x 2") first.
  - The side panel scrolls, so the parts list and warnings are always reachable.
  - Hints in the 3D view: how to turn and zoom the view, and how to move a selected part.
  - Chinese, Japanese and Korean part names show their letters.
- **Instructions:** each part in a step's parts box shows its size (1×16, axle 6), and the parts-list page shows names and colours.
- **For AI assistants (MCP):** a guide to making clear building instructions (the `make_instructions` prompt and the `instructions_guide` tool); "wedo" and LEGO element numbers find WeDo parts; `--help` lists the command-line options; clearer part numbers and connector lengths.

## What's new in 5.0.1

- **No more cmd window** behind BrickCraft when you open it.
- **Greek overhaul:** about 290 new and 12 corrected Greek texts, checked by a second reviewer; more buttons and labels now follow the chosen language, including the whole Render window. The word Render stays in English.
- The Render window's lighting label is now "Lighting", so Greek can translate it correctly.

## What's new in 5.0.0

- **A new look.** A slim top bar (logo, File, Save, Undo/Redo, the model's name, command search, Settings, Help), a ribbon of tabs and grouped buttons in place of the menu bar and toolbar, rounded floating panels, a bottom bar for the build steps, and a view toolbar and axis compass over the 3D view. Every command is still there: in the ribbon, the File menu, or the command search.
- **Themes:** Dark, Light and Studio (the grey look of earlier versions), with the IBM Plex Sans font.
- **AI Assist tab** for the chat and the MCP connection.
- **Choose the graphics card for a render** when the computer has more than one (Render window, Device).
- The Brick Creator and the Instruction Maker use the same top bar and ribbon.

## What's new in 4.3.5

- **Updates ask for administrator rights** when BrickCraft is installed in a protected folder (such as Program Files), instead of stopping with "Access is denied".
- **OpenCode in the chat now knows it is working on your BrickCraft model** and uses BrickCraft's tools, so "make instructions for this project" works.

## What's new in 4.3.4

- **Work plane at the lowest point of the build:** the grid now sits under the lowest brick, and new parts land on it.
- **Start animation** is a little slower and fades as one piece, with no white square.
- **Chat with OpenCode works again** with its free models (they are listed first). Switching to another program starts a fresh chat, and Claude Code errors now say what went wrong.
- **Export and import palettes and custom parts** (`.bcpack.json`) from File > Export As / Import, for the Android companion app.

## What's new in 4.3.3

- **Part palette:** drag the bar under the category list to make it taller or shorter. The categories sit in columns when the bar is wide enough.
- **New logo** on the project page.

## What's new in 4.3.2

- **Web search in the chat works for Ollama and LM Studio models:** with "Allow internet" on, it searches Wikipedia with no setup. Add a Brave Search key in the chat window if you want the whole web.

## What's new in 4.3.1

- **The chat works with more assistants:** Claude Code, OpenCode and Ollama models. You can pick the model and how hard it thinks, attach pictures, and turn internet access on or off.

## What's new in 4.3.0

- **Assistant chat inside BrickCraft:** Help > AI Assistant Chat opens a chat window. It looks
  for AI on your computer, the way Craft Anything does, and lists what it finds: **Claude Code**
  (run with your own sign-in; BrickCraft never sees your account) and models served by **Ollama**
  or **LM Studio** (they run on your computer and nothing leaves it). Pick one, ask for what you
  want ("build a small red house", "check my model", "make instruction pages") and it uses
  BrickCraft's tools to do it on the model you have open, showing each tool it calls. Claude Code
  only gets BrickCraft's tools, not your files or a shell. Programs found but not connected yet
  (OpenCode, Gemini CLI, Codex, Copilot CLI) are listed too; they still work through Help >
  Connect AI Assistants. No setup is needed: the chat starts the tool server itself, on a free
  port if the usual one is taken. `brickcraft --chat` opens the window at start.

## What's new in 4.2.1

- **Parts list after the cover:** a new instruction layout now puts the parts-list page right
  after the cover, before the steps, instead of at the end.
- **Pages panel with icons:** the Instruction Maker's page buttons (Add page, Remove, Undo, Redo,
  Reset, Text, Arrow, Picture, PDF, PNG) are now icon tiles with their names, in a grid.

## What's new in 4.2.0

- **Instruction pages follow Studio's camera:** a step's picture now uses the camera set in
  Studio's Step Editor (angle and turn), so pages from Studio files look like they do in Studio.
  Steps made in BrickCraft keep BrickCraft's default view. Turns about the sideways axes and
  Studio's zoom are not read yet.
- **Step Components:** a step's number, parts list and submodel box can be switched off, as in
  Studio, and the parts list takes the number's corner when the number is off. Over MCP:
  `page_step_component`.
- **Apply to following steps:** `page_step_view` takes `following` to give every later step the
  same camera, and `turn` to add degrees to the yaw.
- **Sculpture colours:** colour no longer splits bricks when a 3D model is turned into bricks
  (as in Studio): each brick takes the colour nearest to its surface, which gives about a third
  fewer bricks on a multi-coloured model.

## What's new in 4.1.0

- **Cartoon renderer:** a new CARTOON tab in the render window: flat bands of light, dark outlines
  around shapes and sharp edges, with sliders for every setting (bands, outline width and colour,
  light direction, colour strength) and a live preview. Also over MCP (`render_cartoon`).
- **3D export with colours and smaller files:** File > Export OBJ / STL now opens an options
  window: selected parts only, colours (OBJ with an .mtl file; STL with per-triangle colour,
  which some programs ignore) and Simplify (Off / Normal / Aggressive), which joins corners and
  removes faces that can't be seen, such as faces between touching parts. Hidden parts are left
  out. Simplify takes a while on big models. MCP `export` has the same options.
- **Render window:** File > Render Image opens the window directly. Adding another model no
  longer takes the mouse away from the camera (hold Shift to turn the camera while moving a
  model). Animations get their own frame width and samples (small by default, so they finish
  in minutes) and show the frame being drawn.
- **Fewer false connection and collision warnings:** studs up to 2 LDU off still connect; parts
  Studio treats as never colliding are skipped; two axles meeting inside a joiner and parts joined
  by studs no longer raise false collisions (the WeDo 4WD Car now checks clean).

## What's new in 4.0.2

- **Windows and panels keep their size:** the render window, the Insert palette and the right
  panel no longer grow by themselves until they fill the main window.
- **Every window can be resized** from any edge or corner.
- **Cleaner menus and toolbar:** duplicate entries left out (Open as .io / LDraw, a second Edit
  Submodel, Return to Upper Model, a second Add Reference Image, a second Instruction Maker, the
  Mosaic export that was Save As); LDD import is under File > Import, PDF instructions under
  Export As, the example model under Help; new Model > Palette and View > Panels submenus. The
  toolbar's Instruction button (the same as the Instructions tab) is gone, and Render opens the
  render window in one click.
## What's new in 4.0.1

- **Set palettes without Studio:** Model > Add Set Palette (or "+ Add Set Palette…" in the palette
  list) makes a palette of a LEGO set's parts from its number, e.g. 45300 (WeDo 2.0) or 9686
  (Simple Machines), using Rebrickable's free lists (about 15 MB the first time); minifigures and
  sets packed inside count too, spare parts don't. It can also make a palette from a model file.
  MCP `add_set_palette` / `palette_from_model`.
- **Seams between bricks** (View menu, Settings): touching bricks no longer look like one block.

## What's new in 4.0.0

- **Greek (Ελληνικά) — work in progress:** choose it in Edit > Settings > General > Language.
  The menus, toolbar, tabs, side panels, welcome screen, Settings and the render window are in
  Greek; other windows and messages are still in English while the translation continues.
  Η ελληνική μετάφραση είναι σε εξέλιξη: ό,τι δεν έχει μεταφραστεί ακόμη εμφανίζεται στα αγγλικά.
- First public release.
## What's new in 0.3.11

- **Ready to be public:** BrickCraft now has no files from BrickLink Studio or PartDesigner
  built in (the Brick Creator's icons are its own drawings), and the tutorial is in its own
  words. It is released under the MIT licence.
- The mouse turns the camera the same way in the render window and in instruction step pictures
  as in the build view.
- **Settings** (Edit > Settings): every setting in one window: theme, parts library (with a
  button to download the official LDraw library), Studio's folder, custom parts, updates, AI
  assistants and privacy. The Help menu is grouped and shorter.
## What's new in 0.3.10.1

- **Render window:** the preview is now a plain 3D view, drawn once each time something changes,
  instead of a live photo-real render, so it no longer slows the computer down. Render still makes
  the photo-real picture.
- Everything for rendering is in the render window: the quick picture moved there
  ("Quick picture…", at the chosen image size and format); the Render tool only opens it.
## What's new in 0.3.10

- **Installer:** run **BrickCraft-Setup.exe**, choose where BrickCraft goes and which parts library
  it uses: download the official LDraw library (free, about 137 MB, from library.ldraw.org; no
  Studio needed), one already on the computer, or BrickLink Studio's. Adds Start menu and desktop
  shortcuts and an entry in Windows' installed apps to uninstall it.
- **Finds BrickLink Studio wherever it is installed** (or lets Setup choose its folder), and reads
  Studio's connection and collision data from there even when you use the LDraw library.
- **Collisions without Studio data** are now judged by the parts' real shapes instead of their
  outer boxes: much closer to Studio's own verdicts, and far fewer false alarms on custom parts
  (servo motors, controller boards). `brickcraft --compare-collisions <models>` measures how often
  BrickCraft and Studio agree.
## What's new in 0.3.9

- **Better collision warnings for shock absorbers, springs and suspension arms:** Studio's
  collision boxes for these parts are thin walls with gaps, so a brick, beam, axle or pin pushed
  through them went unreported. When those boxes miss, BrickCraft now also checks whether the
  parts' own shapes cut into each other (by more than 1.5 LDU). Meshing gears and racks are left
  to Studio's boxes.
## What's new in 0.3.8

- **New Render window:** Render opens a window with a live preview on the left and every
  setting on the right, like Studio's Render Image: quality (Medium, High, Very High, Custom
  samples), solid or transparent background, floor shadow, light preset, direction, rotation
  and strength, lights following the camera, CPU or graphics card, perspective or orthographic
  camera with presets, pan, zoom and field of view, Studio's image size presets or a custom
  size, and PNG, JPG or BMP. Drag the preview to turn the camera, right-drag to pan, wheel to zoom.
- **Focus anywhere:** "Pick focus point" and click the preview to put the depth-of-field focus
  on that spot.
- **Several models in one render:** add more .io or .ldr files, then drag them across the
  floor, right-drag to turn them, or type their place and turn.
- **Surroundings:** a showroom (plank floor, brick walls, steel pillars, ceiling light panels)
  or your own 3D surroundings from an .obj file (with its .mtl colours and lights), sized to fit.
  MCP `render_view` `surroundings`.
- Glowing parts keep their shape and shading when lit instead of turning flat.
- Rotate left / right turns by any angle you type; dragging a rotate arc on the part turns it
  freely (1° steps, 15° with Shift).
- Instruction pages: boxes can be dragged again, and each step's picture has its own camera.
## What's new in 0.3.7

- **Photo-real render on the graphics card:** the path tracer runs as a compute shader on
  any graphics card wgpu supports (several times faster), with the CPU as fallback. The render
  window says which one drew it; "Use graphics card" turns it off.
- **Parts that give off light:** right-click > Emit Light (warm white, white, the part's or the
  current colour, red, green, blue, with a brightness). They show bright in the build view and
  light their surroundings in the render. Saved as a `0 !BRICKCRAFT LIGHT` line before the part.
  MCP `set_light`.
- **Render animations:** a turntable (once round the model) or the build step by step,
  photo-real or quick, saved as a looping GIF and as PNG frames. MCP `render_animation`.
- Tyres, rubber bands and belts render matte (no shine); the Dark lighting is darker.

## What's new in 0.3.6

- **Photo-realistic rendering (File > Render Image):** a path-traced picture of the view, like
  Studio's photo-real render. Plastic with a clear coat, transparent, chrome, metallic, pearl
  and rubber parts by their LDraw colour; Studio, Daylight or Dark lighting; the surroundings,
  a colour or a transparent background with the floor's shadow; depth of field; denoising;
  exposure; quality from Draft to Ultra and sizes up to 4K. The picture improves live in its
  own window with Stop and Save PNG. The quick PNG of the view is still there.
- MCP `render_view` with `photoreal: true` (quality, lighting, background, floor,
  depth_of_field, denoise, exposure).

## What's new in 0.3.5

- **More connections, like Studio:** bars and clips, minifig arms and hands, hinge plates,
  click hinges, turntables and ball joints now connect, read from Studio's own connection files.
  Custom parts use the connection files their .io carries (and Studio's custom parts folder),
  including Studio's newer file layout. A tile snapped onto a plate no longer lands under it.
  `brickcraft --test-connections` snaps 24 kinds of pairs over MCP and checks them.
- **Rotate handles like Studio's:** short dotted arcs with an arrowhead at each end (click one
  to turn that way, Shift for 45°), a yellow hexagon at the pivot and the axis line on hover.
- **Instruction Maker:** Lock Page, Change Layout and Insert (Image, Text, Arrow, Flip, Size
  Guide, Color Guide, Bill of Materials) above the page; a Format / Global Style panel (fill,
  border, corner radius, lines between columns or rows, slot spacing).
- **Size Guide for more parts:** axles, beams, liftarms, pins, bars, tiles, plates and bricks
  drawn at their real size (1:1) with their length in studs, picked in a Create Size Guide
  dialog. MCP `page_style`, `page_lock`, `add_size_guide`, `add_flip`, `add_color_guide`,
  `add_bom_page`.

## What's new in 0.3.4

- **Color Validator works:** the tab beside the Step List lists parts in a colour LEGO doesn't
  make them in (from your Studio install's element list), with the nearest colours each part is
  made in: click a row to select those parts, a colour to repaint them. MCP `color_check` and
  `part_colors`.
- **Colour chooser like Studio's:** search, a column of colour groups, colours by category, and
  colours the selected part isn't made in dimmed (or hidden with "Color not available").
- **Help > Check for Updates:** finds a newer BrickCraft on GitHub, shows what's new, installs it
  and restarts; checks once a day at start and can install by itself. MCP
  `check_for_updates` / `install_update`.
- **Smaller windows:** the right panel no longer slides under the 3D view; long names end in "…".
- Brick Creator over MCP: a plate or tile without a height is one plate high (was three).

## What's new in 0.3.3

- **Parts palette like Studio's:** a palette dropdown (Main, New Parts, Custom Parts, Studio's
  contest and set palettes from your Stud.io folder, your palette folders), tabs Shapes /
  BL Categories / Colors, a category list with pictures and sub categories, and tiles under
  "Category (n)" headings, in the palette's colours with "4x" counts for sets. Categories come
  from your Studio install at runtime. MCP tools `palettes` and `palette_parts`.
- **Snapping and collisions match Studio:** Studio's own connection (.conn) and collider (.col)
  files are read from its install, so models that open cleanly in Studio (e.g. sturdyCar) no
  longer show false loose parts or collisions.
- **Help > Start Tutorial:** Studio's snail tutorial, 19 stages with their checks (MCP `tutorial`).
- **File > Import > 3D model:** turns an OBJ or STL into bricks (Studio's sculpture import), and
  **File > Export As > Mosaic** (.mo). Help > Debug Info.
- Connectivity fixes: stretched studs, narrow stud tubes and hinge joints connect as in Studio.

## What's new in 0.3.1

- **Connect AI Assistants (Help menu):** an MCP server inside the open window, on
  `http://127.0.0.1:8765/mcp` (this computer only), with copyable setup for opencode, Claude Code
  and Claude Desktop. It refuses requests whose Host or Origin is not loopback and sends no CORS
  headers, so a web page cannot call it. See "Connect from the window" below.
- **Split and Merge:** right-click Split turns a plain brick, plate or tile into 1 x 1 units and
  Merge joins a selection back into one part (also MCP `split_selection` / `merge_selection`).
  Parts are recognised from their LDraw description and geometry; slopes, corners and Technic
  parts are not handled.
- **Right-click Add To Palette and Reference Image** now work from the building area.

## What's new in 0.3.0

- **Headless and MCP control:** `--mcp` (an MCP server for AI assistants), `--mcp --window`
  (the same, watching the model change live) and `--headless script.json`. All of them use the
  same window-free editor as the menus. See "Control over MCP" below.
- **Pictures with no window:** `render_view` draws the model on the graphics card offscreen,
  falling back to software drawing.
- **Instruction Maker page designer:** pages holding several steps; step pictures, parts lists,
  submodel callouts and numbers moved and sized by hand; text, arrows, pictures and page setup.
  PDF and PNG pages follow the layout. Studio's own layouts (model.ins) open and are saved back in
  the .io, and unedited files stay byte-identical.
- **Welcome screen, reference images and split viewports:** new, open, example and recent files
  at start; pictures in the building area (kept in the .io like Studio's); up to three more
  views with their own cameras.
- **Brick Creator decals and Studio connection files:** a picture on any face, and the
  connection and collider files Studio reads beside a custom part.
- **Recently used parts and palette folders:** Recent and folder groups at the top of the parts
  palette.
- **LDD import and export:** .lxf / .lxfml files through LDD's own part table (read from the
  Studio or LDD install).

Parts come from the LDraw library (set its folder in Settings, or `LDRAWDIR`);
a small built-in starter set works without one.

## Build and run

```
cargo build
cargo run -- [model.io | model.ldr | model.mpd]
```

Command-line helpers:

| Option | What it does |
|---|---|
| `--export-pdf out.pdf [model]` | write instruction booklet |
| `--check model...` | print connectivity / collision warnings |
| `--roundtrip file-or-folder...` | open, save unedited to a temp copy, compare |
| `--screenshot out.png` / `--self-test out.json` | automated checks |

Unfinished menu commands are greyed out with the reason.

BrickCraft keeps its own custom parts in `%LOCALAPPDATA%\BrickCraft\CustomParts` (Brick Creator
parts go there) and also reads the custom parts you already have in Stud.io's folder.

| Option | What it does |
|---|---|
| `--creator` | start in the Brick Creator |
| `--instructions` | start in the Instruction Maker's page designer |
| `--welcome` / `--viewports` | open the welcome screen / the split view (also in screenshot runs) |
| `file.part` | open a PartDesigner or Brick Creator part in the Brick Creator |
| `--mcp` | MCP server on stdin/stdout, no window (see below) |
| `--mcp --window` | the same server with the window open: you watch each change happen |
| `--headless script.json` | run a list of tool calls with no window; exits 1 at the first failing step |

## Control over MCP

An AI assistant (Claude Code or any MCP client) can build models and design parts in BrickCraft
through the same code the menus and tools use. Register the installed copy:

```
claude mcp add brickcraft -- "$env:LOCALAPPDATA\BrickCraft\brickcraft.exe" --mcp
```

(`%LOCALAPPDATA%\BrickCraft\brickcraft.exe` from cmd.) Add `--window` after `--mcp` to watch the
model change live in the BrickCraft window.

### Connect from the window

Help > **Connect AI Assistants (MCP)** starts a Streamable-HTTP MCP server inside the running
window on `http://127.0.0.1:8765/mcp` (the port is editable, and only this computer can connect).
The same window answers the tool calls, so changes appear live and the window must stay open.
The dialog has a **Copy** button for each client:

- **opencode** — an `opencode.json` entry, either `type: "local"` (launch
  `brickcraft.exe --mcp --window`) or `type: "remote"` with the in-app URL.
- **Claude Code** — `claude mcp add --transport http brickcraft http://127.0.0.1:8765/mcp`, or
  `claude mcp add brickcraft -- "<path>\brickcraft.exe" --mcp --window` for stdio.
- **Claude Desktop** — `%APPDATA%\Claude\claude_desktop_config.json` with the program as the
  command, or `npx -y mcp-remote <url>` (needs Node.js) for the in-app server.

The server can start with the window: **Start server** remembers the choice in `settings.json`
(`mcp_server`, `mcp_port`), and **Stop server** turns it off. `--mcp --window` is unchanged for
clients that launch BrickCraft themselves; the in-app server is for attaching to a window that is
already open. `GET /health` answers `ok`; `POST /mcp` is the MCP endpoint. The server listens on
127.0.0.1 only, sends no CORS headers, and answers 403 to any request whose `Host` or `Origin` is
not loopback, so a web page you visit (or a DNS name rebound to 127.0.0.1) cannot call its tools;
programs such as opencode, Claude Code and mcp-remote send no `Origin` and are not affected.

**Register the copy, never `target\debug` or `target\release`.** A running MCP server keeps its
program file locked, and a locked file in `target\` makes the next build fail. `./install.ps1`
builds the release program and copies it to `%LOCALAPPDATA%\BrickCraft\brickcraft.exe` (it also
runs as part of `./build.ps1`); it can update the copy even while a server is running.

What the tools cover:

- Models: `new_model`, `open_model`, `save_model` (.io / .ldr / .mpd), `model_info`, `list_parts`,
  `search_palette` ("2x4", "technic beam", "3001"), `list_colors`, `check_model`,
  `part_numbers` (what a motor or a tyre can do), `gear_ratios` (with the torque of its motors),
  `export` (ldr, mpd, io, obj, stl, dae, pov, csv, wantedlist, pdf).
- Building: `place_part`, `select`, `move_selection`, `rotate_selection`, `clone_selection`,
  `delete_selection`, `split_selection`, `merge_selection`, `glue_parts`, `split_joint`, `set_color`, `hide_parts`,
  `show_parts`, `undo`, `redo`.
- Steps and submodels: `add_step`, `remove_step`, `goto_step`, `move_to_step`, `create_submodel`,
  `import_model`, `release_submodel`, `list_submodels`.
- Any finished menu command: `run_command` with the original's handler name (the list is in the
  tool's description; dialogs and panels stay in the window).
- Brick Creator: `creator_new`, `creator_open`, `creator_add_brick`, `creator_add_stud`,
  `creator_add_bottom`, `creator_add_accessory`, `creator_cut_hole`, `creator_add_decal`,
  `creator_add_lamp`, `creator_list`, `creator_delete`, `creator_save` (.part), `creator_export` (the
  part can be placed at once).
- Lights: `set_light` (a whole part, or its lights one by one), `part_lamp` (which lights a part has,
  and lights of your own).
- Reference images: `add_reference_image`, `list_reference_images`, `set_reference_image`,
  `remove_reference_image`.
- Instruction pages: `page_list`, `page_add`, `page_remove`, `page_template`, `page_layout`
  (move or size a box), `add_text`, `add_arrow`, `add_image`, `remove_item`, `page_setup`,
  `page_undo`, `export_instructions` (PDF or PNG pages). Page positions are mm from the top-left.
- Pictures: `render_view` returns a PNG drawn on the graphics card with no window (software
  drawing if there is no graphics card), and can save it to a file.

Positions are in studs across and plates up (a brick is 3 plates; up is positive), or raw LDraw
units with `"units": "ldu"`. A `--headless` script is a JSON list such as
`[{"tool": "place_part", "args": {"part": "3001", "color": "Red"}}, {"tool": "save_model", "args": {"path": "out.io"}}]`.
Set `BRICKCRAFT_DATA_DIR` to keep settings and Brick Creator parts in another folder (the tests
do this so they never touch yours).

## Licence

BrickCraft is released under the MIT licence (see `LICENSE`). It contains no files from
BrickLink Studio or PartDesigner: when they are installed, BrickCraft reads their parts library
and connection data where they are, on your own computer. See `CREDITS.md`.

LEGO® is a trademark of the LEGO Group, and BrickLink® and Studio belong to the LEGO Group's
BrickLink; neither sponsors or endorses this project.