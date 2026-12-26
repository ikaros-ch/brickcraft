# Credits and outside files

## Files of the original programs copied into this program

None. The Brick Creator's tool icons are drawn by BrickCraft itself (`src/icons.rs`); the
PartDesigner icons used before were removed.

## Files of the original programs used at runtime

Nothing below is copied into this program, its source or its repository. These are read
where they are, on the owner's own computer, only when nothing else is configured, and only
in normal use (the automated screenshot and self-test never open them). Both folders can be
changed in Settings.

| What | Path | Used for |
|---|---|---|
| Studio's bundled LDraw parts library | `C:\Program Files\Studio 2.0\ldraw\` — `parts\`, `parts\s\`, `p\`, `p\48\`, `UnOfficial\parts\`, `UnOfficial\p\`, `LDConfig.ldr` | part shapes, part names and categories for the palette, colour table |
| BrickCraft's own custom parts | `%LOCALAPPDATA%\BrickCraft\CustomParts\parts\` | parts made in the Brick Creator (written by BrickCraft) |
| The owner's Stud.io custom parts | `%LOCALAPPDATA%\Stud.io\CustomParts\` — `parts\`, `p\` | the owner's own parts, shown under "Custom"; Brick Creator's Export to Studio can also write a part into `parts\` when the owner ticks that box |
| PartDesigner's primitives | `C:\Program Files\PartDesigner\primitives\` — `accessories.txt`, `system\`, `parts\`, `p\` (path from `%LOCALAPPDATA%\Stud.io\partDesignerPath.txt`) | the "More" accessories and the pieces of opened PartDesigner `.part` files |
| PartDesigner's samples | `C:\Program Files\PartDesigner\Sample\sample1-4.part` and `.png` | the Recent list on Brick Creator's welcome screen |

Studio's connection and collision files (`connectivity\`, `collider\`) are read from the Studio install when there is one (found in its default folder, Windows' installed-apps list or on any drive, or chosen in Settings), never copied. Without them, snap points and collisions are worked out from the LDraw part shapes.

Studio files opened and saved by the editor (`.io`) are the owner's own models.

## Parts library

The LDraw parts library is made by the LDraw.org community and published under the
Creative Commons Attribution licence (CCAL / CC BY). LDraw™ is a trademark of the Estate of
James Jessiman.

## Set part lists

Model > Add Set Palette downloads Rebrickable's free database files (sets, inventories, inventory
parts, minifigures, sets in sets, colours, part relationships) from rebrickable.com when asked,
and keeps them in BrickCraft's folder. They are not part of this program.

## Software

Rust crates: eframe / egui and wgpu (UI and 3D), weldr (LDraw parsing), zip, flate2, image,
glam, rfd, serde_json, bytemuck, windows-sys, arboard and parry (Apache-2.0; where shapes touch in *Play*). Their licences are in
their crates.

What the buttons of known game controllers are called (`assets/controllers.txt`) comes from the
[SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) project (zlib licence, at the top of that file).

## Pictures

`assets/logo.png`, `assets/icon256.png` and `assets/splash.gif` were made by the owner.

LEGO® is a trademark of the LEGO Group, which does not sponsor or endorse this project.

## Fonts

- Text on PNG instruction pages uses Ubuntu Light, the font egui ships (`epaint_default_fonts`),
  under the Ubuntu Font Licence 1.0. Its outlines are read with `skrifa`. PDFs use the PDF
  standard fonts Helvetica and Helvetica-Bold (nothing is embedded).

## Interface look (5.0.0)

| What | Source | Licence |
|---|---|---|
| IBM Plex Sans (`assets/fonts/IBMPlexSans-Variable.ttf`) | IBM Corp., https://github.com/IBM/plex | SIL Open Font License 1.1 (`assets/fonts/IBMPlexSans-OFL.txt`) |
| Colour values of the dark and light themes (`src/look.rs`) | The design tokens of SolidCraft's themes (https://github.com/tangency-labs/solidcraft) | MIT OR Apache-2.0 |

Only those colour values were taken. The layout code and every icon are BrickCraft's own;
SolidCraft's name, logo and icon artwork (its separate brand licence) are not used.
