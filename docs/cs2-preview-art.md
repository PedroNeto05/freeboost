# CS2 preview art

The "Crosshair & HUD" tab of the CS2 screen draws a preview of the game. The images below are game art (Valve's), cut
from screenshots of CS2. The images belong to Valve and are outside FreeBoost's GPL-3.0-only license.
Code and data around them live in `src/previa/`, so they can be replaced in one place.

The four video profile screenshots in `src/assets/cs2-profiles/` also contain Valve game art. They belong
to Valve and are outside FreeBoost's license too.

`src/previa/ak/` (weapon and scenery):

- `fundo.webp`: the scene without weapon or HUD.
- `padrao.webp`: hands and AK-47 at the default viewmodel. Also the still picture shown when WebGL is not available.
- `esquerda.webp`, `completa.webp`: the weapon in the left hand and the parts outside the default frame.
- `malha.json`: where each cut sits and the depth mesh used to move the weapon (data, not a picture).

`src/previa/hud/` (HUD and radar):

- `top-fixed`, `bl`, `bl-fixed`, `bc`, `bc-fixed`, `br`, `br-fixed`, `dim`: score, money, health, ammunition and weapons.
- `radar-map`, `letterA-fixed`, `letterB-fixed`, `player-fixed`: the radar. The dark background, round or square, is
  `fundo.webp` blurred and darkened by the app; its strength was measured on a capture. With the scoreboard open, the square radar has the framing of a capture: the whole map, north up.
- `name`, `name-fixed`: the place name, in Portuguese. English draws it as text.
- `sprites.json`: the position of every cut on a 1920x1080 screen.

Drawn by the app, not cut from the game: the crosshair, the radar border and north mark, the teammate marks, the player
count cards, the telemetry, the glow around the held weapon and the generic avatars (the C4 on the player's own reuses
the icon inside `br` as a mask). Players, counts and telemetry values are samples.

Checked pixel by pixel against the game: only the static cross. The other shapes, colors and sizes follow the game's
public files and guides. Not confirmed in the game yet: the radius of the arcs in crosshair style 7, the half outline
on curves, the teammate letters in Portuguese and the look of the radar map without additive blending.

The preview is an approximation: the game has the last word.
