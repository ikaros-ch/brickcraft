---
name: brickcraft-playgrounds
description: Makes places to drive in and halls to show models in for BrickCraft's Play workspace, built from LEGO plates and bricks - off-road courses with hills, mud and jumps, race tracks, parkours, city blocks, showrooms. Use it when someone asks for a playground, a track, a course, terrain, a ramp park, a showroom or a stage for their brick model, or wants to change one that they have, even if they don't name BrickCraft.
---

# Playgrounds and showrooms for BrickCraft

You describe the place in JSON, BrickCraft builds it, and the person drives through it in *Play*.

## What you need
BrickCraft's own tools (`make_playground`, `playground_guide`, `play`, `open_model`). If you don't have them, BrickCraft isn't
connected yet. Tell the person one of these and stop there:
- In BrickCraft: *Help > AI Assistant Chat*, and ask there. Nothing to set up.
- For Claude Code, in PowerShell, once:
  `claude mcp add brickcraft -- "$env:LOCALAPPDATA\BrickCraft\brickcraft.exe" --mcp --window`

`make_playground` is in BrickCraft 7.1.0 and later. If the other tools are there and this one isn't, BrickCraft needs *Help > Check for Updates*.

## How to do it
1. Call `playground_guide` and read all of it. It has every key, the paints, and the sizes that work. Don't write a
   description from memory: a wrong name is refused.
2. Have a model open. If none is, `run_command` with `bc:ExampleCar` opens a small car with a motor. Never replace a
   model that has changes the person hasn't saved. For a showroom any model does.
3. Decide the size, the line of the road with its heights, and one idea for each stretch. Ask only if you can't guess what the place is for.
4. `make_playground` with the ground and the roads. Look at the picture, read `look_at_this`, mend it with `change`.
5. Add what stands on it and what can be pushed. Look from the places that matter with `views`.
6. Drive it with `play`: over the start, up the steepest place, through the jump, round the lap (`"line": true` tells
   where the road goes). Mend what the car can't pass.
7. Save it with a name (`"save": true`), and tell the person in two sentences what is in it and that it waits in *Play*
   under *More places*.

## Changing one that is there
`make_playground` with nothing but `"describe": true` tells what lies on the floor now, and `"open": "<name>"` brings back a
saved one. Then send only the difference with `change`. Saving over an old one needs `"replace_saved": true`: ask first, or
give it a new name.
