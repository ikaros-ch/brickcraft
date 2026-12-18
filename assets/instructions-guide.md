# Making clear building instructions with BrickCraft

Follow this when someone asks you to make building instructions for a model. The reader is a
builder, often a child, holding a pile of real parts: every page must be possible to follow
without guessing.

## 1. Check the model first
- `open_model`, then `check_model` and `stability_check`. Fix loose parts and collisions
  before making pages: instructions for a model that falls apart are wrong.
- `model_info` and `list_parts` tell you the parts, colours and current steps.

## 2. Plan the steps (the most important part)
- Build from the bottom up, the way hands would: base first, then what sits on it.
- Few new parts per step: 1–3 for young builders (age 5–8), up to 5–6 for older ones. Never
  more than about 8.
- Every new part must be visible in its step's picture. If it would be hidden behind or
  under earlier parts, add it in an earlier step or turn the view (`page_step_view`).
- Parts that hold each other go in the same step or the holder first (a pin before the beam
  that goes on it). Never a step whose parts would float until a later step.
- Repeat assemblies (two identical wheels, two arms) become a submodel (`create_submodel`):
  built once and shown "×2" instead of twice.
- Put the parts into steps with `add_step`, `move_to_step` (part indices from `list_parts`,
  which are line numbers, not counts) and check each with `goto_step` + `render_view`.

## 3. Pick the views
- Keep the same camera angle from step to step; a builder loses their place when the model
  jumps around. Turn it only when a side becomes hidden, and then keep the new angle.
- When the builder must turn the real model over, add the flip sign (`add_flip`) on that
  page.
- `page_step_view`: `yaw`/`turn` to turn, `pitch` to tilt, `zoom` so the new parts are large;
  `following: true` gives the same view to the steps after it.

## 4. Lay out the pages
- `page_setup` for the paper; `page_template` for steps per page (1–2 for young builders,
  up to 4 for older ones). Keep a step's picture, its parts list and its number together.
- Every step shows its parts list (`page_step_component` … `parts`, visible) with the right
  colours and counts.
- Add a Size Guide (`size_guide_candidates`, `add_size_guide`) on every page that uses an
  axle, beam or long plate whose length is easy to confuse (axle 3 vs 4).
- Add a Color Guide (`add_color_guide`) when similar colours appear together (light and
  dark bluish grey, black and dark brown).
- End with a Bill of Materials (`add_bom_page`): every part with its count, for checking
  the box before starting.

## 5. Look at the result before you finish
- `page_list` to see every page; `export_instructions` with `format: "png"` and look at the
  pages (or `render_view` of single steps).
- Read them as the builder would. On every page ask: can I see every new part? Do I know
  its colour and length? Can I tell where it goes? Is anything left floating?
- Fix what fails, then `export_instructions` (`pdf`) for the final file and `save_model`.

## Words to use
Plain and short. Name parts as the builder sees them ("grey axle, 4 long"), not by part
number. Say what the picture can't (which way a motor's cable points, push until it clicks).
