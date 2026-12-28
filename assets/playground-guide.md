# Making playgrounds and showrooms with BrickCraft

Follow this when someone asks you for a place to drive in, an off-road course, a race track with hills, a
parkour, a city block, a hall to show a model in, or anything else that lies on the floor of BrickCraft's *Play*.
You describe the place; BrickCraft builds it from LEGO plates and bricks, and cars feel all of it.

The tool is `make_playground`. It needs a car in the open model (`open_model`, or `run_command` with
`bc:ExampleCar`). Then `play` drives the car there.

## The way to work
1. **Ask at most one question**, and only if you can't guess: what is it for? Otherwise decide yourself.
2. **Start from an example** when it helps: `{"example": "off-road"}` `{"example": "playground"}`, `{"example": "derby"}` or `{"example": "showroom"}` lays one and gives
   you its whole description to change.
3. **Make a plan on the map first.** Write down the size, the line of the road with a height at every place, and one
   idea for each part of it. A place is good when every stretch has something of its own.
4. **Ground first, then what stands on it.** Lay it with the ground and the roads only, look, and mend it. Then add
   blocks, signs, trees and things to push.
5. **Look at the pictures every time**, and read `look_at_this` in the answer: it lists what is too steep, bends too
   tightly, stands on a road or lies beside the ground. Use `views` for the spots you are not sure about.
6. **Change, don't repeat:** `change` with `replace`, `remove` and `add` alters what lies there; you needn't send all
   of it again.
7. **Drive it** with `play` (`seconds`, `ahead`, `right`): over the start, up the steepest place, through the jump.
   With a lap, `play` tells `track.line` when you call it with `"line": true`: steer along it. Mend what a car can't pass.
8. **Save it** with a name (`save`: true). The person then finds it in *Play* under *More places*. Tell them so, in a
   sentence or two, with what there is to do in it.

## Places, heights and turns
- Places and sizes are `[ahead, right]` in studs, from the middle of the ground: ahead is up on the picture from above.
- Heights are in plates (a brick is 3). Ground can rise 2 plates from one stud to the next, no more.
- `turn` is in degrees to the right, seen from above. At 0 a thing looks ahead.
- 125 studs are one real metre. A normal LEGO car is 8 to 20 studs wide and 15 to 40 long.
- The build list is done from first to last. What comes later goes on top: a road after a hill cuts into it, a
  `paint` after a road covers it.

## The description
```json
{ "name": "Volcano",
  "ground": { "size": [300, 300], "high": 6, "paint": "earth", "rough": 8, "grain": 60, "steep": "rock" },
  "build": [
    { "what": "hill", "at": [0, 0], "size": [200, 200], "high": 70, "flat": 0.3, "paint": "rock" },
    { "what": "level", "at": [0, 0], "size": [44, 44], "round": true, "high": 52, "soft": 12, "paint": "lava" },
    { "what": "road", "lap": true, "closed": true, "wide": 28, "soft": 16, "paint": "dirt", "edge": "sand",
      "through": [[-120, 0, 8], [-90, -90, 12], [0, -118, 20], [90, -90, 12], [120, 0, 8], [90, 90, 14], [0, 118, 22], [-90, 90, 12]] },
    { "what": "gate", "at": [-120, 6], "turn": 270, "wide": 36, "text": "VOLCANO" },
    { "what": "scatter", "of": ["stone", "cypress"], "count": 50, "clear": 6 }
  ],
  "things": [ { "kind": "ball", "at": [-120, 60] } ] }
```

### ground
| key | what it does |
|---|---|
| `size` | 16 to 1600 studs each way, and at most 1500000 studs in all |
| `high` | how thick it is everywhere (plates) |
| `paint` | what covers it |
| `rough`, `grain`, `seed` | soft hills everywhere: how high (plates), how far apart (studs), and which ones |
| `steep` | another paint for slopes, e.g. `rock` |
| `edge` | `slope` (it runs down to the floor all round) or `wall` (cut off straight: for halls and pads) |

### Shaping the ground
| what | keys |
|---|---|
| `hill` | `at`, `size`, `high` (less than 0 digs a hole), `flat` 0 to 0.95 (how much of its top is level), `turn`, `paint` |
| `ridge` | `through`, `wide`, `high`: a long hill, or a ditch when less than 0. A place can have its own height as a third number |
| `level` | `at`, `size`, `round`, `turn`, `high` (exactly so high), `soft` (how wide the slope round it is), `paint`: pads, ponds, stages |
| `rough` | `at`, `size`, `round`, `high`, `grain`, `seed`: uneven ground. `grain` 6 to 10 shakes a car, 40 and more rocks it |
| `waves` | `at`, `size`, `turn`, `high`, `every`: ridges across the way ahead (washboard) |
| `jump` | `at`, `size`, `turn`, `high`, `paint`: rises the way it is turned, and ends there. It begins gently; with `"even": true` it is as steep everywhere |
| `paint` | `paint`, with `at` and `size` (`round`, `turn`), or with `through` and `wide` for a line |
| `road` | `through`, `wide`, `paint`, `edge` (another paint along both sides), `soft` (how wide the slope beside it is), `rough`, `closed`, `lap` |

A road is drawn smoothly through its places. A third number is its height there; without any, it follows the ground.
`"lap": true` with `"closed": true` gives it the lap clock: the lap begins at its first place and goes the way they are
listed, and the car begins behind that. Only one road can have it.

### What stands on it
All have `at` and `turn`, and `up` to stand higher (plates). All of it falls apart into its bricks when a car runs into it
or keeps pushing it; `"firm": true` makes one stay whole (walls of a hall, cliffs, towers).

| what | keys |
|---|---|
| `block` | `size`, `high` (plates, by 3), `colour` or `colours` (its rows from below, repeated), `top` (the colour of tiles on it): walls, houses, stages, stairs, cliffs. `glow` 0 to 100: how strongly its bricks shine |
| `sign` | `text` (up to 24 letters, Latin or Greek, and digits), `scale` 1 to 4, `colour`, `back`, `glow` (of the letters) |
| `gate` | the same with `wide` (studs between its towers): a car drives through |
| `tree`, `cypress`, `bush`, `stone`, `log`, `lamp`, `lantern`, `blue-light`, `orange-light`, `tyres`, `barrier`, `fence`, `pillar`, `garage` | `scale` 0, 1 or 2 |
| `oak`, `fir` | large trees built of bricks; `scale` 0, 1 or 2: 13, 19 or 28 studs high and more. Give them `clear` 5 beside roads |
| `spectators`, `fans` | minifigs on a scaffolding with lamps, 8, 16 or 24 studs wide by `scale`; they look ahead, so turn them to the road |
| `part` | `part` (any part of the library, e.g. `"3062b.dat"`), `colour` |
| `row` | `of` (one of the names above), `through`, `every` (studs from one to the next; 0: one after another), `scale`, `up` |
| `scatter` | `of` (a name or a list), `count`, `scale`, `seed`, `clear` (studs it keeps from roads), and `at` with `size` for only a part of the ground. It keeps off roads, water, mud and the car's start |
| `start` | where the car begins, when there is no lap |

### Machines
They move by themselves, and a board on each shows a number. All have `at`, `turn` and `scale` 0, 1 or 2; the ground under
them becomes level by itself. A car drives on from behind (against `turn`) and stops in the middle. At most 12.

| what | what it does |
|---|---|
| `scales` | shows the grams on it |
| `lift` | takes the car up to `high` (30 to 600 plates), waits, and falls away under it: a free fall. The number is the height in cm |
| `press` | two walls press the car from both sides with 30, 60 or 120 N by `scale`. The number is the force |
| `shaker` | four plates shake it: all together, left against right, front against rear. The number says how much of the shaking gets through to the car (100 %: all; good springs make it less) |
| `cannon` | shoots bricks at a car up to 100 studs ahead of it, and counts the hits |
| `rivals` | an arena `wide` 100 to 800 studs across with `count` 1 to 8 cars. As soon as a car drives in they ram it and each other, lose pieces, and fall into bricks. The number is how many are left; when none is, all begin again |

`rivals` drive on whatever is there and take no `scale`: shape the ground as you like, but give their arena a wall
(`block` with `firm`: true, 15 plates high) a little outside it. Your car comes in from behind.

They need room: 50 to 100 studs from one middle to the next. `play` with `visit` puts the car before one, and `machines` in
its answer tells what each shows. With `break_off` on, weak cars come apart in them.

`things` are loose or for driving over, as in `play`: `{"kind": "ball", "at": [10, 5], "turn": 0, "size": 1}` with `ramp`,
`bumps`, `stairs`, `wall`, `cone`, `ball`, `brick`, `brick-wall`, `light` (bricks that shine), `pallet` (with a load, for forklifts), `barrel` or `model` (with `file`, and `loose`). Their places are from the
middle of the ground too.

### Paints
`grass` (soft: less grip), `dry`, `earth`, `dirt`, `sand` (loose), `gravel` (loose), `rock`, `mud` (slippery), `water` (slippery),
`snow` (loose), `ice` (hardly any grip), `lava`, `asphalt`, `concrete`, `wood`, `marble`, `black`. Or the number of a
LEGO colour (see `list_colors`), or your own: `{"colours": [15, 4], "laid": "checks", "every": 4}`. `laid` is `studs`, `tiles`,
`mixed`, `checks` or `planks`, and `like` takes over how another paint grips: `{"like": "ice", "colours": [15]}`.

## What works
**Roads.** `wide` 2 to 3 times the car: 28 to 40 studs. Bends need at least 40 studs from the middle of the circle to
the road, 60 for a car with long wheelbase. A slope of 15 studs on 100 is nice, 30 is hard work, over 36 few cars get up. To
climb `h` plates at 25 on 100 a road needs `h` × 1.6 studs of length.

**Off-road.** 12 to 20 plates between the low and the high places of the ground, one mountain of 60 to 100. Moguls: hills of
18 studs and 7 plates in two rows, not side by side. Washboard: `waves` 3 or 4 high every 12. A side slope: a `ridge` along the
outer half of the road. Logs: `row` of `log` with `scale` 0 and `up` -1. A jump: 10 to 14 plates high on 30 studs, with 60
straight studs behind it. Ford: a road that dips, with a `water` road across it afterwards.

**Showroom.** 100 to 160 studs, `edge` `wall`, a floor of large checks or `marble`. A stage in the middle: `level` with
`soft` 3 and a height of 3 to 6, wide enough to drive up. Two walls of `block` at the back and one side, so that the camera looks in from
the others. Lamps and plants in the corners, a `sign` high on the wall, `start` on the stage with a `turn` of about 205:
the person then sees the model from the front with the walls behind it, until it drives.

**City or parkour.** `ground` of `concrete` with `rough` 0, `asphalt` roads with a `paint` line in the middle (14 or 15, `wide` 1),
houses of `block` in two or three colours, lamps in a `row` every 40 studs, ramps and stairs as `things`.

**Night.** At night (`"sky": "night"` in `play`) everything that shines lights up what is round it: lamps, lanterns, `glow` 6 to
20 on signs and blocks. Lanterns in a `row` every 30 studs along a road and one large shining sign look best, above all in a
photo-real picture.

**Test ground.** `concrete`, level, with the machines in a row on each side and room to turn between them. A moose test: a
lane of cones 26 wide and 70 long, 55 studs further on one of 28 beside it and 26 long, and after another 55 the first
lane again. See the example `stress-test`.

**Derby.** `rivals` 180 to 260 studs wide with 4 to 6 cars; more on less room get stuck. `dirt` where they meet, `mud` along the
wall, one low mound in the middle, two jumps, some barrels as `things`, spectators all round. A firm wall of 24 blocks makes
a circle. See the example `derby`.

**Colours.** Two or three paints that belong together and one bright colour for what matters (gates, jumps, the
stage). Trees in groups with room between them look better than an even spread: use several `scatter` with `at` and `size`.

## Before you say that it is done
- `look_at_this` is empty, or you know why each line of it is meant.
- The picture from above and at least two `views` look right: nothing floats, nothing is cut in half.
- A car got round it or up on it with `play`, on `power` 1.
- It has a name and is saved.
