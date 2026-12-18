# Making clear building instructions with BrickCraft

Follow this when someone asks you to make building instructions for a model. The reader is a
builder, often a child, holding a pile of real parts: every page must be possible to follow
without guessing. The rules below follow how LEGO® Education's own WeDo 2.0 instructions
are made (Race Car, Luna Rover, Drive, MILO...), which children aged 7 and up use.

## How LEGO's own instructions progress
- One step per page for young builders, landscape, a big step number at the top left and the
  step's parts box beside it (picture and count of each new part).
- Very few new parts per step: usually 1–3, at most 4–5. A 70-part model takes ~25 steps,
  a 300-part model ~70. One single part per step is fine when it matters (a motor, the hub,
  a long axle).
- Lengths are never left to guesswork: an axle's length is written in a small circle next to
  its picture, and a 1:1 size guide is shown where lengths are easy to confuse.
- The model keeps the same angle from page to page. It turns only when the new parts go on a
  side you can't see, and stays turned while work continues there.
- A part that goes into something (an axle through a hole, a pin into a beam) is shown just
  outside its spot with an arrow showing the direction it goes in.
- Sub-assemblies (a gearbox, a front bumper, an arm) are built on their own from their
  first part in empty space, with the step numbers continuing. Then one step with no new
  parts joins them to the main model, with a long arrow from the sub-assembly to its place.
  A very small sub-assembly (an axle with a bush) may sit in a framed side box instead.
- Order: base and frame first; motor, hub and electronics in the middle; wheels, tyres, belts
  and cables last (they would hide or get in the way of everything else).
- Left and right copies (two wheels, two side beams) go in the same step as "2x" when the
  picture shows both sides or the second side clearly mirrors the first.

## 1. Check the model first
- `open_model`, then `check_model` and `stability_check`. Fix loose parts and collisions
  before making pages: instructions for a model that falls apart are wrong.
- `model_info` and `list_parts` tell you the parts, colours and current steps.

## 2. Plan the steps
- Write the plan down before touching the model: for every step, which parts (part file
  and position) and why they come now. Base first, then upwards and outwards.
- 1–3 new parts per step for ages 6–9, up to 4–5 for ages 10–14; never more than 6.
- Every new part must be visible in its step's picture. If it would be hidden behind or
  under other parts, add it in an earlier step, give it its own step, or turn the view.
- Parts that hold each other go in the same step or the holder first (a pin before the beam
  that goes on it). Never a step whose parts float until a later step. A gap between parts
  that later parts must bridge needs its size shown: build the part that sets the gap first
  (the axle or beam that joins them), or say the gap in studs in a text.
- A sub-assembly built on its own: make it a submodel (`create_submodel`). Its steps are
  listed with its parts, and the step that places it is the "join" step.

### Putting parts into steps safely
Part indices are the part's line in the model file, and adding a step or moving a part
changes the lines after it. So:
1. `list_parts` and note each part by its file and position, not only its index.
2. Make all the steps first: `add_step` as many times as you need.
3. Work from the last step back to the first. Before every `move_to_step`, call `list_parts`
   again and take the indices from that fresh list.
4. When done, `list_parts` once more and check every part shows the step you meant. Then
   `goto_step` + `render_view` for each step and look at it.

## 3. Pick the views
- Keep one camera angle for as many steps as possible. Turn it (`page_step_view` `yaw` or
  `turn`) only when the new parts are on the far side, and keep the new angle for the
  following steps (`following: true`).
- Tilt (`pitch`) so the top and one side are both visible; look straight down only when
  every new part is on top.
- `zoom` so the new parts are large; the whole model need not fit when work happens in one
  corner.
- When the builder must turn the real model over, add the flip sign (`add_flip`) on that
  page.

## 4. Lay out the pages
- `page_setup` landscape; `page_template` keeps one step per page for young builders (each
  step already gets its own page; changing one page's template doesn't re-flow the others,
  and two steps on a landscape page make flat, small pictures).
- Every step shows its parts box (`page_step_component` … `parts`, visible). It shows each
  part's count and its size (1×16, an axle's length).
- A Size Guide (`size_guide_candidates`, `add_size_guide`) on every page with an axle or a
  long beam, in the part's own colour.
- A Color Guide (`add_color_guide`) when similar colours appear together (light and dark
  bluish grey, lime and green, black and dark brown).
- An arrow (`add_arrow`) from a part's picture position to its spot when the direction
  matters (axles going through holes, pins pushed in), and on join steps from the
  sub-assembly to where it goes.
- BrickCraft adds a parts page at the start by itself. Add a Bill of Materials at the end
  (`add_bom_page`) only when the builder needs a checklist after building; don't add both
  for a short model.
- The cover already shows the model's name, part count and a picture: don't add a second
  title over it with `add_text`.
- Words (`add_text`, short, plain) only for what a picture can't show: "push until it
  clicks", "the cable points backwards", "leave a 2-stud gap".

## 5. Look at the result before you finish
- `export_instructions` with `format: "png"` and open EVERY page, not a sample.
- Read each page as the builder would and ask: Can I see every new part? Do I know its
  colour and length? Can I tell where it goes and which way round? Would the model hold
  together at this point? Does the picture look like my model did one page ago?
- Fix what fails, export again and look again. Then `export_instructions` (`pdf`) for the
  final file and `save_model`.

## Words to use
Plain and short. Name parts as the builder sees them ("grey axle, 4 long"), not by part
number. Say what the picture can't (which way a motor's cable points, push until it clicks).
