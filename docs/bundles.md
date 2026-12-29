# Bundles: `.brick` files

A bundle is one file that adds a set of parts to BrickCraft, with what the parts' own files can't say: English
names, sockets, colours, the cables that go into those sockets, and palettes. [BUNDLES.md](../BUNDLES.md) lists the
ones there are.

- [Install or remove one](#install-or-remove-one)
- [Make one](#make-one)
- [What is in it](#what-is-in-it)
- [Publish it](#publish-it)
- [Your own cables and sockets, without a bundle](#your-own-cables-and-sockets-without-a-bundle)
- [Your own lights, without a bundle](#your-own-lights-without-a-bundle)

## Install or remove one

Any of these installs a bundle, or brings the one you have up to date:

- Double-click the `.brick` file in File Explorer. BrickCraft sets itself up for these files the first time it starts.
- Drop it on BrickCraft's window, or use *File > Open*.
- *File > Import > Bundles of parts (.brick)…* also lists the bundles on GitHub, with an *Install* button each.
- Ask an AI assistant that is connected to BrickCraft (its `bundles` tool).
- In a terminal: `brickcraft --install-brick <file>`.

The parts go into your custom parts folder (`%LOCALAPPDATA%\Stud.io\CustomParts`, unless you chose another in
Settings), so BrickLink Studio has them too after a restart. The rest goes into `%APPDATA%\brickcraft\bundles\<id>`.
If you already had a different file with the same name, yours is kept there, in `replaced`.

*Remove* in the same window (or `brickcraft --remove-brick <id>`) takes away what came with the bundle and puts your
own files back. A file you changed since stays. Parts and cables in a model you saved stay in that model; the cables
only bend again when the bundle is there.

Nothing in a bundle is run: it is only parts and text.

## Make one

1. Make a folder with a `bundle.json` and your parts in it, as [below](#what-is-in-it).
2. *File > Import > Bundles of parts (.brick)…*: tick the [palettes](#palettesname) that should go with it, press
   *Make a .brick file…* and choose the folder. The file is written beside it. (Or
   `brickcraft --make-brick <folder> [file.brick]`, or ask an AI assistant.)
3. Try it: install it, place its parts, then remove it.

BrickCraft checks everything first and says what is wrong, and which files it left out because it has no use for them.

## What is in it

A `.brick` is an ordinary zip file with another ending:

| In the bundle | What it is |
|---|---|
| `bundle.json` | Its name and version. The only file it must have |
| `parts/*.dat` | The parts, as LDraw files (`parts/s/` for pieces of parts, `p/` for primitives) |
| `connectivity/*.conn` | Studio's connection points, named like the part |
| `collider/*.col` | Studio's collision boxes, named like the part |
| `part-extras.txt` | English names, sockets, lights and colours |
| `flexible/*.json` | Kinds of cable or hose |
| `flexible/*.dat` | The plugs of those cables |
| `palettes/*` | Palettes: lists of parts to pick from the dropdown above the parts, such as what is in a kit |
| `README.md`, `LICENSE`, other `.txt` and `.md` | Kept with it |

Parts you export from the Brick Creator are in `%LOCALAPPDATA%\BrickCraft\CustomParts`, those from Studio's PartDesigner
in `%LOCALAPPDATA%\Stud.io\CustomParts`, both already in these folders. Copy `.conn` files from there, not from inside an
`.io` file: Stud.io uses another layout in a model, and stops responding when it finds that one in its folder.
BrickCraft refuses a bundle that has one.

Limits: 50,000 files, 256 MB for one file, 2 GB in all.

### `bundle.json`

```json
{
  "format": 1,
  "id": "robot-lamps",
  "name": "Robot lamps",
  "version": "1.0.0",
  "author": "You",
  "about": "One line that says what is in it",
  "page": "https://github.com/you/robot-lamps",
  "brickcraft": "5.3.0"
}
```

It needs `format` (always 1), `id`, `name` and `version`. The `id` has small letters, digits and `-` only, 40 at most.
Never change it: installing a bundle replaces the one with the same `id`. `brickcraft` is the oldest version that can
use the bundle.

### `part-extras.txt`

One line for each thing to say about a part. Lines that start with `#` are notes.

```
name <part> = <English name>
conn <part> = <socket> x y z  ax ay az  [turn] [dot]
conn <part> = <connection> x y z  ax ay az  [from to]
color <part> = <LDraw colour>  x y z  x y z
lamp <part> = <faces>  [x y z  x y z]  <red> <green> <blue> <strength> [on] <Name>
turn <part> = <gear> teeth  x y z  ax ay az  radius
turn <part> = motor | servo  x y z  ax ay az  [from to [built]]
motor <part> = speed strength  [speed strength]
wheel <part> = x y z  ax ay az  radius width  [speed strength]
ball <part> = x y z  radius
grams <part> = weight
shift <part> = ring | joiner  x y z  ax ay az  half
shift <part> = socket | dogs | fork  x y z  ax ay az
shift <part> = drum  x y z  ax ay az  zx zy zz  distance  <24 numbers>
plug <name> = <socket>
power <part> = yes | no | <socket>  [what belongs there]
engine <part> = idle top torque [cylinders]
clutch <part> = from full
gears <part> = forward reverse most
brake <part> = disc x y z  ax ay az
brake <part> = caliper strength  x y z  ax ay az
spin <part> = <what> times  x y z  ax ay az  radius width
belt <part> = <what> radius  pieces thick  z z  <x y radius of each pulley>
needs <part> = <socket> power | start | <what> | -  <what is said without it>
gives <part> = <what>
```

`<part>` is the part's file name without `.dat`, or its description (the first line of the file, without the `0`).
Places are in the part's own LDraw coordinates: 20 units are a stud, 2.5 are a millimetre, and y points down.

- **`name`**: the name BrickCraft shows, and finds the part by. A part's own name in Chinese or another script follows
  in brackets; one in Latin letters is replaced.
- **`conn` with a socket**: a place where a cable plugs in. `x y z` is where, and `ax ay az` the way it opens, towards
  the cable. The plug's top is at the part's top (at its -z side when the socket opens up or down); `turn` turns it by
  quarter turns. `dot` moves the mark you click that far back into the part.
- **`conn` with a connection**: `Stud`, `AntiStud`, `Pin`, `PinHole`, `Axle`, `AxleHole`, `Bar` or `Clip`, for a part
  whose own files lack it, or `DrivingRing` and `RingJoiner`, which go together, as do
  `DiffGear` (the back of a small gear) with `DiffSeat` (its place in a differential), and `DiffCrown` (the big gear that
  closes an open differential) with `DiffCase`: `ax ay az` is the way out of
  the gear or into the place, and one number after it turns the part by that many quarter turns. For a pin, axle or
  hole, `from` and `to` say how far it runs along its direction.
  A pin hole's open ends take studs too, without a line of their own.
  Screws: give the screw one `Bar`, from the underside of its head (`from` 0) to its tip, and a name with the word
  "Screw" in it. Every hole it goes through, also a washer's or nut's, is a `Clip` as long as the part is thick there. The
  screw then goes in up to its head, into pin holes as well, and what it holds lies one against the other.
- **`color`**: gives a colour to the uncoloured faces inside a box, from its low corner to its high one.
- **`lamp`**: a spot that can light up, such as an LED. `<faces>` are the ones that shine: `all`, or those of one LDraw
  colour (`16` is the colour the part was given), and with a box only the ones wholly inside it. `round` and `square` are
  a flat patch of their own that fills the box, for a spot that isn't a face. Then come its usual colour (0 to 255 each),
  how strong it is (4 is normal, a small LED needs 20 to 40), `on` if it is lit as soon as the part is placed, and its
  name, which starts with a letter. A line for a piece that parts are made of gives all those parts the light. A part's
  own file can say the same: `0 !BC_LAMP <faces> …`.
  A part with more than 8 lights, such as a display, is shown as a picture to draw on. Write its lines row by row, from
  the top left dot to the bottom right one, with names such as `x0 y0`.
- **`turn`**: what turns in a part, for the *Movement* tool. `motor` and `servo` turn the axle that is pushed into them:
  `x y z` is a point on that axle's line and `ax ay az` its direction. With an axle hole on that line in either side of
  the part, what is in the one turns together with what is in the other. A `servo` goes to and fro, a `motor` round and
  round. `from` and `to` are the first and the last angle a servo knows, such as `0 360`, and `built` is the one it
  stands at in the model as it is built (the middle one when it isn't there); without them 0 is how the model is
  built. A BrickCraft that doesn't know these numbers yet reads the servo from its name. `<gear>` is `spur`, `double` (double bevel), `bevel`, `crown`, `knob`, `worm`, `rack` or `internal`, then come
  the number of teeth, the middle of its teeth, its axis and the radius at which it meets others (1.25 for each tooth
  of a usual LEGO gear). A part needs no line when its name says it: one with an axle hole and `motor`, `servo` or
  `gear … tooth` in its name.
- **`motor`**: how fast a motor or servo turns and how strong it is, for *Play*: its turns a minute with nothing to push,
  and the newton centimetres at which it stops (1 kg·cm is 9.8). One line counts for all its outputs; where they differ,
  write one for each, in the order of the part's `turn` lines. A servo whose axle leads to a wheel goes round and round; if
  it then stands for another motor of the same shape, that one's speed and strength come after its own. Without it a motor has 150 and 10, a servo 60 and 10. Since
  BrickCraft 7.6.3; older ones skip the line.
- **`wheel`**: a wheel that is drawn in the part itself and has a motor of its own, as in a robot that is a single part.
  It then drives in *Play*, and its wheels turn in *Movement*. `x y z` is the middle of the wheel and `ax ay az` its
  axle, pointing so that the wheel turns clockwise when you look along it and the robot goes ahead. All faces of the
  part that lie within `radius` of the axle, and within half of `width` to either side of the middle, turn with the
  wheel, so make these just large enough. `speed` is in turns a minute with nothing to push, and `strength` in newton
  centimetres, where the motor stops; without them it is a small one (150 and 8). Write one line for each wheel.
- **`ball`**: what such a robot rolls on beside its wheels, such as a ball or a small roller: its middle and radius.
- **`grams`**: what the part weighs, with its battery. Without it the weight is worked out from its size.
- **`shift`**: what a part does in a gearbox. A `ring` slides on a `joiner` and turns with it: `x y z` is its middle (for
  a ring that of its groove), `ax ay az` the way it slides and `half` how far it reaches to either side. A `socket` is
  the side of a gear that the ring's teeth go into: its middle, and the way it opens. Pushed 4 units in, the ring takes
  the gear along, and 10 units in it stops. `dogs` are such teeth on a part that always sits in the gear beside it. A
  `fork` reaches into the ring's groove: its tip, and the way it pushes. A `drum` does the same as it turns: its middle
  and axis, the direction in which its first angle looks, how far its axle is from the ring's, and for each 15 degrees
  from there the lowest place along its axis that the ring can have.
- **`plug`**: two names that push into each other, such as a board's edge and its slot. The part with the first then
  snaps into the part with the second.

- **`power`**: for the *Realistic* switch of *Play* and *Movement*, where a motor runs only when plugs and cables lead from
  it to something that has power. With a socket, such as `EdgeSlot micro:bit / CLUE`, the part has power as long as something is
  plugged in there; what follows is what the person is told to put in. `yes`: always, as a battery; `no`: never. A part needs
  no line when it has several ports and no wire of its own, as a hub does, or `battery box` in its name.

A later BrickCraft may know more kinds of lines. An older one still installs the bundle and skips them; when you make a
bundle, a line your BrickCraft doesn't know is refused.

A socket's name has letters, digits, `-` and `_`, and starts with a letter. Any name works; cables ask for it by name.
Use one of these when the same cable fits, and your part works with the cables that are already there:

| Socket | What it is | Its place |
|---|---|---|
| `Ev3` | EV3 and NXT socket (built in) | The middle of its mouth |
| `PoweredUpPort` | WeDo 2.0, SPIKE and Powered Up port (built in) | The middle of its mouth |
| `PowerFunctionsPort` | 2 x 2 Power Functions port (built in) | Over its middle, as high as its plug's cable, pointing the way that leaves |
| `PoweredUpWire`, `PowerFunctionsWire` | The end of a motor's or sensor's own wire (built in) | Where the wire ends, pointing on |
| `Rj11` | RJ11 socket | The middle of its mouth |
| `ThreePin` | 3 pins: ground, power, signal | 28 out from the foot of the middle pin |
| `MotorPort` | 2-pin motor port | 26 out from between the feet of its pins |
| `I2cPort`, `I2cPins` | 4-pin I2C header, and a module's pins that push into it | The spot in the header the pins' tips reach. The header points out, the pins to their tips |
| `EdgeSlot`, `Edge` | micro:bit slot, and the edge that pushes into it | The same way: the spot the edge reaches |
| `ServoWire`, `MotorWire` | A servo's or motor's own wires | Where they leave it, pointing away |

The last six rows belong to the [Robotic bricks](https://github.com/ikaros-ch/robotic-bricks-bundle) bundle, which has
their cables.

#### Petrol engines

BrickCraft 7.10.0 or later runs these in Play and turns them in Movement.

- **`engine`**: turns a minute when it idles and at most, its torque (newton centimetres), and from BrickCraft 7.13.0 how many
  cylinders it has, for its sound (2 without that).
- **`clutch`**: turns a minute at which it begins to grip, and at which it holds fast. From BrickCraft 7.13.0 also as shares of
  the engine's most, `42% 62%`, for one clutch that suits several engines. The driver can hold it open too
  (Q, or B or circle on a controller): from BrickCraft 7.11.0.
- **`gears`**: how many times the engine turns for one turn of the shaft that comes out, forwards and (negative)
  backwards, and the most torque it passes on. It also has the brake.
- **`brake`**: a disc brake for *Play*, from BrickCraft 7.13.0. The `disc` has an axle hole and says where its middle is and
  the way of its axle. The `caliper` says where the middle of the disc must be that it grips, and with how many newton
  centimetres it holds it. While the brake is pressed it slows only the axle of that disc, driven or not.
- The end of each shaft is a socket whose name ends in `Shaft`, with a `plug` line for what goes on it
  (`plug MyCrankShaft = MyCrankHoleShaft`). What is joined by them, from the engine on, turns together. The last part,
  the gearbox or an adapter for an axle, has a `turn … = motor` and a `motor` line for what comes out of it.
- **`spin`**: the part's faces inside a cylinder (its middle, the way of its axis, its radius and width) are seen to
  turn: so many `times` for each turn of `crank` (the engine), `behind` (behind the clutch), `out` (the shaft that
  comes out) or `starter` (the engine while it is started). For `throttle` and `lever` (of the gears) `times` is the
  angle in degrees.
- **`belt`**: a belt round pulleys, about the part's z. The radius it is driven with, how many alike pieces it is
  drawn in, how thick it is, from where to where along z, then the pulleys with the belt on them. Draw each piece with
  faces of its own.
- **`needs`**: in a realistic project that socket must lead to something, by cables and through other parts: `power`,
  `start` (power, without which the starter doesn't turn either), what another part `gives`, or `-` for anything.

### `flexible/<id>.json`

A kind of cable or hose for the Flexible tool. The file's name is its `id`: small letters, digits and `-`.

```json
{
  "name": "Lamp lead",
  "hint": "Click a lamp (its mark), then the battery.",
  "start": { "sockets": ["LampPort"], "plug": "lamp-plug.dat", "sticks_out": 12 },
  "end": { "sockets": ["BatteryPort"] },
  "wires": [0, 4],
  "thickness": 3,
  "pitch": 5
}
```

| Field | What it says |
|---|---|
| `name` | Its name in the list. The only field it must have |
| `hint` | What the tool asks for before the first click |
| `wrong` | What it says when a click doesn't fit |
| `also` | Other names an assistant may use for it |
| `el` | Greek `name` and `hint` |
| `start`, `end` | What each end goes into. Without `end`, both ends are alike. Without `start`, it goes between any two connectors and hangs loose |
| `wires` | Its wires' colours from left to right: LDraw numbers, or `"0x2RRGGBB"` for any other. 16 is the colour it is placed in |
| `thickness` | Of one wire |
| `flat` | How many times as wide as it is thick (1 is round) |
| `pitch` | From wire to wire at a plug |
| `twist` | The length in which the wires go round each other once (0: they don't) |
| `ribs` | `true` for a ribbed hose |

For `start` and `end`: `sockets` are the names it fits, `plug` is a file beside this one (nothing for bare wires), and
`sticks_out` is how far from the socket's place the wires begin. All sizes are in LDraw units.

A plug's file is a small LDraw part. In it, `0 0 0` is the socket's place, x points right, y down and z out of the
socket, towards the cable. It may use parts from the library. Colour 16 is the cable's colour.

If two bundles have a cable with the same `id`, BrickCraft uses one of them. One of your own always wins.

### `palettes/<name>`

A palette is a text file in Studio's own format. Its file name, without any ending, is the palette's name. You don't
have to write one: tick your set palettes and palette folders under *Palettes to put in the .brick file you make*, and
BrickCraft puts them into the folder. Studio's own set palettes are listed there too.

To write one yourself:

```
~*Lamp kit
0
-1
0 3001.dat
1 Brick 2 x 4
2 4
4 10
0 lamp.dat
1 Lamp
```

The first three lines are `~*` with the name, a number, and `-1`. Then come the parts, one after the other: `0` and the
part's file, `1` and its name, `2` and its LDraw colour, `4` and how many there are. A part without `2` is shown in the
colour you are building with, and one without `4` shows no number.

If someone already has a palette with the same name, theirs is listed. Palettes need BrickCraft 5.4.0 or later; an older
one installs the rest of the bundle without them. Studio only shows the ones in its own folder,
`%LOCALAPPDATA%\Stud.io\Buckets\Folders`; copy them there to have them in Studio too.

## Publish it

1. Put the folder in a GitHub repository, and make a release with the `.brick` attached. Name the file `<id>.brick`.
2. This address then always gives the newest version:
   `https://github.com/<you>/<repository>/releases/latest/download/<id>.brick`
3. BrickCraft's Bundles window shows the table in [BUNDLES.md](../BUNDLES.md). To get your bundle into it, open an issue
   with that address.

Name the release's tag `v` and the version in `bundle.json` (`v1.2.0`): that is how BrickCraft sees that there is something
newer, for a bundle in the table or with its repository as `page`. People find the update under *Help > Check for Updates*.
A `.brick` file they open or drop on the window is passed over for a newer release, when GitHub has one and can be reached.

Only pack parts you may share, and say in its README where they come from.

## Your own cables and sockets, without a bundle

Choose *Build > Make > Flexible*, then *My own…*:

1. **Sockets on parts:** type a name such as `LampPort`, press *Click a part to put it there*, and click the face of the
   part. Every copy of that part then has the socket, in every model. The numbers move it, and *↻* turns the plug.
2. **Cables and hoses > Make a new one…:** give it a name, colours and sizes. For *Between sockets*, type the socket's
   name. To give it a plug, select any part in the model and press *Use the selected part as its plug*, then choose the
   side the cable leaves from and how deep it goes in.
3. *Save*. The cable is in the Flexible tool's list and chosen: click one socket, then the other.

An AI assistant can do the same with the tools `cable_socket` and `flexible_kind`, for example: "Give the 2 x 4 brick a
socket called LampPort on its front, and make a red and black lamp cable for it."

They are kept in `%APPDATA%\brickcraft\bundles\mine`. To share them, copy `flexible` and `part-extras.txt` from there into
your bundle's folder.

## Your own lights, without a bundle

Select any part and press *Add a light to a part…* in the side panel, or right-click a part and choose *Emit Light > Only
one spot of a part…*. Then click the spot that should light up:

- **On something small,** such as an LED or a window, its own faces become the light.
- **On a big face** you get a round spot where you clicked.

It is lit at once on the part you clicked. Every copy of that part has the light, in every model, switched off until you
switch it on in the side panel. *…* beside it changes its name, usual colour, strength, place and size, or removes it.

An AI assistant can do the same with the tool `part_lamp`, for example: "Give the 2 x 2 tile a round green light called
Signal in the middle."

They are kept as `lamp` lines in the same `part-extras.txt` as your own sockets.

**On a part you design yourself**, use the *Light spot* tool of the Brick Creator. Choose *A round spot*, *A square spot*
or *The faces there* in the bar above, and click. *The faces there* lights a whole component you drew, such as a small
brick, or one LED of a part you opened. The light goes into the part's own file, so it works wherever the part goes. A
part opened with *Open in Brick Creator* keeps the lights it has. An AI assistant uses the tool `creator_add_lamp`.
