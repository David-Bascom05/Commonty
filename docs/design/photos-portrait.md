# Portrait, beside Meitu

Every tool of Meitu's portrait, body and video portrait menus, with its
counterpart in Portrait (photos.md, Portrait: the spec). Gone through again at
each release of the tab. This is the plan; what is built is in "Built and not
yet" at the end.

Read on 2027-01-01 from Meitu's own pages: the App Store's version notes 12.6.0
to 12.26.6 (March to December 2026), the features and academy pages of
meituxiuxiu.com (June 2025 to December 2026), and the Mac app's listing. Names
marked ° were found only in others' guides, some of them years old.

**Not seen.** In every picture we found, the rows of sliders for the face, eyes,
nose, lips, legs, chest and hips run off the edge, so a few more sliders may
exist. Whoever has the app open should compare them by hand once. Meitu's web
editor shows no portrait menu.

How each of ours is done:

- **sums**: worked out from the photo itself and the places found in it.
- **shape**: the person is bent and the background is not.
- **makes**: a part of the picture that was never photographed has to be made up
  (an opened eye, straight teeth behind a brace). That takes a model that makes
  pictures of people. None we found may be both used and passed on, with training
  pictures whose terms allow it, so these wait for one (internal/photos-portrait-models.md).

## Skin

| Meitu | Here | How |
| --- | --- | --- |
| Smooth (light, medium, strong; whole or brushed), its "texture" mode° | `skin.smooth`, always with its texture kept | sums |
| Skin texture, skin detail, HD skin° | `skin.detail` | sums |
| Even skin; yellow correction | `skin.even`; `skin.warmth` to the cool side | sums |
| Whitening, tone by a picked colour, tone history | `skin.light` both ways, `makeup.foundation` with any colour | sums |
| Match face and body tone | `skin.match` | sums |
| Shine removal; highlights | `skin.shine`; `skin.glow` | sums |
| Spots and acne, by themselves or by a tap; the same on the body | `skin.blemishes`, a tap (`spots`) | sums |
| Moles | kept by Auto; taken out by a tap only | sums |
| Concealer brush, contour pen's skin tone | `conceal`, a brush | sums |
| Wrinkles: forehead, eyes, smile lines, neck°, lips°, and a brush | `skin.forehead`, `.frown`, `.crow`, `.folds`, `.lips`, `.neck` | sums |
| Plump and lift: cheeks, midface, inner corner; forehead, tear trough, eye socket, chin, nose base, mouth corners° | `skin.plump`, and by place `plump.cheeks`, `.forehead`, `.trough`, `.socket`, `.chin`, `.nose`, `.mouth` | sums |
| Cakey makeup mended | `makeup.mend` | sums |
| Hair on arms and legs | `skin.hairs` | sums |

## Eyes, teeth, mouth

| Meitu | Here | How |
| --- | --- | --- |
| Dark circles; tear trough | `eyes.under`; `plump.trough` | sums |
| Bright eyes; red veins° | `eyes.iris`, `eyes.whites` | sums |
| Catchlight | `eyes.light` | sums |
| Coloured lenses in five sizes; pupil size | `eyes.lens` with any colour, `eyes.pupil` | sums, shape |
| Red-eye (not in Meitu's list) | `eyes.red` | sums |
| Double eyelid, seven kinds, each eye apart | `makeup.crease` in styles, each eye apart; `eyes.lid` | sums |
| Size, height, length, distance, up and down, tilt°, inner corner°, lower lid° | `eyes.size`, `.tall`, `.wide`, `.apart`, `.up`, `.tilt`, `.corner`, `.lower` | shape |
| Puffy lid, lid lift | `eyes.puff`, `eyes.lid` | sums, shape |
| Gaze; closed eyes opened | `eyes.gaze`; `eyes.open` | makes |
| Teeth whitened, stains | `teeth.white`, `teeth.stains` | sums |
| Teeth straightened, brace taken off | `teeth.straight`, `teeth.brace` | makes |
| Smile: mouth corners lifted | `mouth.smile` | shape |
| A smile, a laugh, a closed smile, a stern face; mouth closed° | `mouth.laugh`, `mouth.close`, `mouth.stern` | makes |
| Lips fuller, size°, position, tilt, M shape° | `mouth.full`, `.size`, `.up`, `.tilt`, `.bow` | shape |

## Brows and lashes

| Meitu | Here | How |
| --- | --- | --- |
| Position, thickness, spacing, tilt, arch | `brows.up`, `.thick`, `.apart`, `.tilt`, `.arch` | shape |
| Shape and colour apart | `brows.fill` with any colour, and the above | sums |
| Lashes in styles | `makeup.lashes` in styles | sums |

## Hair

| Meitu | Here | How |
| --- | --- | --- |
| Volume, crown, root lift in two strengths, flat and greasy hair fluffed | `hair.volume`, `hair.crown`, `hair.grease` | shape, sums |
| Stray hairs: all, face, edge | `hair.strays` | sums |
| Silky, glossy | `hair.silky`, `hair.gloss` | sums |
| Dyed: natural, bright, by hand; streaks and a gradient; the contour pen's hair | `hair.colour` with any colour, over all, the tips or streaks (styles), or by a brush (`dye`) | sums |
| Grown-out roots | `hair.roots` | sums |
| Hairline, forehead's height; hair round the face | `hair.line`; `face.forehead`; `hair.frame` | shape |
| Thin places and a wide parting filled | `hair.fill` | sums |
| New hair grown; straight, curly, short, a fringe, flying strands | `hair.grow`, `hair.style` | makes |

## Makeup

| Meitu | Here | How |
| --- | --- | --- |
| Whole looks with a strength, by kind | `look`, ours and a person's own, with a strength | sums |
| Look copied from a photo | `look` from a photo (its colours by place) | sums |
| The old makeup neutralised | `makeup.clear` | sums |
| Foundation; lipstick in colours, finishes and blends; lip liner | `makeup.foundation`; `makeup.lips` (matt, satin, gloss, blurred); `makeup.lipline` | sums |
| Shadow, liner, lashes; under-eye fullness | `makeup.shadow`, `.liner`, `.lashes` in styles; `makeup.aegyo` | sums |
| Blush by place and colour, highlight, contour, men's contour, nose shadow | `makeup.blush` in places, `.highlight`, `.contour`, `.nose` | sums |
| Moles, freckles, dimples; glitter | `makeup.mark`, `.freckles`, `.glitter` | sums |
| Painted motifs, tattoos, hair accessories | Markup's stickers and pen: on the photo, not on a person | there |
| Left and right apart; anchor points moved | every tool of a pair takes `left` and `right`; `points` | sums |

## Face

| Meitu | Here | How |
| --- | --- | --- |
| Width, small face, short face, smooth outline, V face, ready shapes, a shape saved | `face.width`, `.size`, `.short`, `.smooth`, `.v`; ready shapes and a person's own | shape |
| Temples, cheekbones, jawline, chin's length, pointed chin | `face.temples`, `.cheekbones`, `.jaw`, `.chin`, `.point` | shape |
| Double chin, and its Pro | `face.under` | sums, shape |
| Head size, crown, forehead, midface, philtrum, lower face | `face.head`, `hair.crown`, `face.forehead`, `.middle`, `.philtrum`, `.lower` | shape |
| Nose: size, lift, wings, root, bridge, tip, columella° | `nose.size`, `.up`, `.wings`, `.root`, `.bridge`, `.tip`, `.length` | shape, sums |
| Both sides alike | `face.even` | shape |
| Head turned, tilted, leaned | `face.turn`, `.nod`, `.lean`, a few degrees | shape |
| Beard taken off or drawn | `hair.beard`: fuller and darker where it grows; taken off waits | sums, makes |
| Face made sharper by a model | Remove's "Sharper" (photos.md), which makes up no face | there |

## Body

| Meitu | Here | How |
| --- | --- | --- |
| One press in five styles | ready shapes: natural, athletic, muscular, long, slim | shape |
| Height, or a zone stretched; long legs | `body.height`, `body.legs` | shape |
| Waist, belly (two), thigh, calf, leg, straight legs | `body.waist`, `.belly`, `.thighs`, `.calves`, `.straight` | shape |
| Arm, upper arm, forearm | `body.arms`, `.upper`, `.forearms` | shape |
| Shoulders squared, trapezius, neck's length and width, straight back | `body.shoulders`, `.square`, `.trapezius`, `.neck`, `.slimneck`, `.back` | shape |
| Chest lifted and sized, hips | `body.chest`, `.lift`, `.hips`, `.seat` | shape |
| Head smaller beside the shoulders | `face.head` | shape |
| Lines of belly, chest, neck and limbs stronger | `body.muscle` | sums |
| Push brush in five sizes, and one that brings back | `push`, any size, and `hold` | shape |
| Background kept straight, and a repair after | always; `hold`, a brush, keeps more | shape |

## Everyone, video

| Meitu | Here | How |
| --- | --- | --- |
| One press, with a strength; styles of it | Portrait Auto, with a strength; a person's own settings saved | sums |
| The effect rubbed out in a place | `hold` on any tool's effect | sums |
| Several faces, each by itself or together | each person, or everyone | |
| Many photos at once | the same settings on many, one step to undo | |
| A group photo worked on with friends | a shared album's edits (photos.md, Sharing), not this tab | |
| Video and motion photo: the above without the made-up ones, set apart for parts of it; fill light; head to shoulders | step 4, every tool but those that make | |
| Whole faces redrawn in a style ("younger", "Korean", "refined") | not done: it makes another face. Auto and looks keep the person's own | |

## The groups, whole

photos.md's table of groups, with what Meitu has and it lacked.

| Group | Tools |
| --- | --- |
| Skin | Smooth with its texture kept, detail, even tone, lighter or warmer tone, face and body alike, shine and glow, wrinkles by place, fuller places (cheeks, temples, under the eyes), blemishes by themselves or by a tap, hairs on arms and legs, a concealer brush |
| Eyes | Under-eyes, whites, iris, catchlight, colour (lenses), pupil, size, height, length, distance, position, tilt, corners, eyelids, closed eyes, gaze, red-eye |
| Teeth and mouth | Whiten, stains, straighten, brace, smile and other expressions, lips' colour, fullness, size, position, tilt and bow |
| Brows and lashes | Position, thickness, distance, tilt, arch, fullness, colour |
| Hair | Volume, crown, stray hairs, smoothness, gloss, grease, roots, colour over all or in streaks, hairline, thin places, beard, fringe and other styles |
| Makeup | Foundation, blush, contour, nose shadow, highlight, eye shadow, liner, crease, lashes, lipstick and its line, freckles, marks, glitter; whole looks, a person's own or taken from a photo; mending smudged makeup, clearing it |
| Face shape | Width, length, jaw, chin, double chin, temples, cheekbones, forehead, middle and lower face, nose by its parts, mouth, head size and a small turn of it, fullness, both sides alike; ready shapes and a person's own |
| Body | Height, neck, shoulders, back, chest, waist, belly, hips, arms and legs by their parts, straight legs, muscle; ready shapes; a free push and pull |

## What was missing from our spec

Missing from photos.md's table, and added here: the skin's detail, glow and match with the body;
fuller places of the face; catchlight and eyelids; position and tilt of eyes,
brows and mouth; hair's gloss, smoothness, thin places; freckles and marks; both
sides alike; neck, chest, back and single parts of arms and legs; settings
copied from a photo.

## Built and not yet

- **Finding** faces, their parts, hair, skin and bodies (`core/photos/portrait`,
  internal/photos-portrait-models.md).
- **Settings**: every slider is a line in one table, `SLIDERS`
  (`core/photos/core/src/portrait.rs`). What was found of a person is kept inside
  their own settings in the edit, so it is sealed with it and goes with it.
- **Drawn** (`core/photos/render/src/portrait`): the sliders in that table for skin,
  lines by place, fuller places, eyes and teeth, a tap on a spot, the concealer
  brush, the brush that holds a place, and what Auto sets.

- **Brows, lenses, makeup** (`core/photos/render/src/portrait/makeup.rs`): a colour
  takes the place of the skin's own; the light on the face, pores and lines stay.
  One darker than the skin darkens it fully, a lighter one in part, so that blush
  is seen on dark skin and is not chalk there. Lashes and brow hairs are drawn one
  by one, always the same for the same photo.
- **Hair** (`core/photos/render/src/portrait/hair.rs`): where it is comes from the
  model, its edge from its own colour. Strays go where they end near the head: one
  that touches a line going on behind it stays, as that line does. A parting is
  filled only between hair on two sides. The hairs on the neck, arms and legs go,
  not a mole, and nothing on the face: brows, lashes and lines are there.
- **Looks** (`core/photos/core/src/portrait_looks.rs`): ten whole looks, each with a
  strength. The edit keeps the look whole, and a slider set by hand counts over it. A
  look chosen takes the place of the makeup there was.
- **The face's shape** (`core/photos/render/src/portrait/shape.rs`, what each tool
  bends in `bends.rs`): face, eyes, brows, nose, mouth, and the hair's volume, crown,
  line and frame. The person is a layer with an outline of their own; that layer
  bends, the photo behind it does not. Where they were and are no more, the photo is
  gone on with from beside it, lines first (`behind.rs`; the idea: Criminisi, Pérez
  and Toyama, 2004). Plus is more of what a slider's name says. Everything set bends
  at once, so nothing is drawn twice, and it is made less where it would fold over.
  It comes after every other tool. Auto and looks never bend.
- **The body's shape** (`body.rs`): limbs nearer to their bone or further, the trunk
  by how wide it is seen to be, shoulders with the arms that hang from them, height
  and legs from the feet up with the head as large as it was. It goes by the joints
  that are seen; a tool whose joints are not does nothing. Nobody grows out of the
  photo: where there is no room over them they grow less. An arm beside the trunk, and
  the other leg, stay. Muscle makes the light and shade on bare skin stronger and
  draws none. **Push** takes what of the person is under the brush along, stroke after
  stroke.
- **A look from a photo** (`worn.rs`): the lips, blush, eye shadow and liner of a face
  in another photo, as that photo is shown, are measured by place and worked back to
  the pigment, so they suit another skin. The edit has colours and strengths: not
  which photo, and not who. What a bare face may have by itself is left out. The
  bounds for that are from 497 faces in NASA's public photos: on 428 nothing was
  seen. So light makeup is not seen, nor a shadow about as dark as the skin; lashes,
  contour and brows are not measured. A face with its eyes under 40 pixels apart is
  not guessed at. The tab has it once Photos has one way to choose a photo (#2513's);
  the device's side of it (`portraitLook`) is there.
- **Ready shapes** (`core/photos/core/src/portrait_shapes.rs`): five for the body, four
  for the face, with a strength. One sets those sliders and is nothing more, so each
  is moved on by hand.
- **On a film** (`core/photos/portrait/src/follow.rs`, `core/photos/render/src/portrait/
  film.rs`, `before.rs`): every second picture is looked at, and the first after a
  cut. Somebody goes from one picture to the next by where they are and how large;
  nobody's face is compared, so whoever leaves and comes back is somebody new, and
  has only what was set for everybody. Each picture is given what the ones just
  before and after it say too; an eye that shuts is shut in time. Spots and the
  conceal brush go along on the face. A tool comes and goes with somebody over four
  pictures. What was seen behind somebody, or filled, is kept while the camera can be
  followed, by hand too. Keep and Push are a photo's alone.
- **A video** (`app/photos/src/photos_portrait_film.rs`, `core/storage/ffmpeg/src/
  clip.rs`, `film.rs`, `remake.rs`): drawn anew and saved beside the one it is from,
  which stays, with its sound, date, place and caption. Up to a minute long, at most
  1080 by 1920, 30 pictures a second, as H.264. Who is in its first picture has the
  numbers; `all` is whoever comes later too. What is made of a hidden one is hidden
  from its first moment, and one hidden or locked while it is worked on leaves
  nothing. Its pictures are never on the disk. One is made at a time, on a Linux
  computer that has ffmpeg; elsewhere it says so.
- **The tab** (`app/web/screens/photos/portrait.js`): who is in the photo by their
  faces, or everyone; a group, one of its sliders, left or right where there are two;
  Auto; a tap on a spot, the concealer brush, the brush that keeps a place. A tap on
  a face picks it.
- **By hand** (`portrait_points.rs` in photos-core; `bends.rs`, `hair.rs`): 29 places
  of a face have a name, and `points` keeps how far each is moved in the face's own
  measure, the distance between its eyes, across and down. So they hold for a turned
  head and go along in a video. One can go 0.45 of its reach at most, so that a face
  does not fold; in the tab they are dots to draw, under Move. `dye` is a brush line
  with a colour, and only hair takes it. On made-up faces, tones 1, 4, 7 and 10 with
  dark and with fair hair: 99 to 100 % of the hair under the line took the colour,
  and nothing beside it changed on the face or the wall. Seven places moved on a head
  leaned by 12 degrees, tones 2 and 9: what was there is found where it was moved to,
  and nothing out of its reach changed.
- **For agents**: `photos.faces`, and `portrait` in `photos.edit` (below).

Not yet: a person's own looks; a shape of one's own kept; the tab on a video (the
editor opens photos only; `portraitFilm` is there for it, with how far it is, a look at
the first picture and a stop); the film in a motion photo; a video's own pictures a
second, and its HDR.

## Makeup, per skin tone

On made-up faces of the ten tones of the Monk scale
(`core/photos/render/tests/portrait_makeup.rs`). Nobody's real face was painted.

| | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Lips, degrees of hue from the colour named | 1.3 | 1.2 | 1.2 | 1.1 | 0.9 | 0.7 | 0.5 | 0.5 | 0.2 | 0.2 |
| Blush at 60, how far the cheek looks from before | 0.067 | 0.062 | 0.064 | 0.053 | 0.037 | 0.039 | 0.050 | 0.060 | 0.067 | 0.069 |
| Eye shadow at 60, violet | 0.122 | 0.116 | 0.121 | 0.106 | 0.082 | 0.038 | 0.033 | 0.044 | 0.056 | 0.062 |
| Contour at 60 | 0.059 | 0.058 | 0.059 | 0.056 | 0.058 | 0.073 | 0.070 | 0.057 | 0.046 | 0.038 |
| Highlight at 60 | 0.047 | 0.049 | 0.047 | 0.049 | 0.050 | 0.063 | 0.060 | 0.048 | 0.040 | 0.033 |
| Makeup taken off again, percent | 77 | 76 | 74 | 73 | 65 | 61 | 52 | 36 | 37 | 35 |

How far is in Oklab, whose steps are as wide to the eye among dark colours as among
light ones; 0.02 is just seen. Darker skin gets more pigment for the same strength:
with the same amount, blush on tones 6 to 10 was 0.022 to 0.026. A shadow darker than
the skin, as the Evening look's, still shows little on the darkest tones.

By the spec's own rule taking makeup off is **not done**: it does less on dark
skin. `makeup.mend` has no measure yet.

## Hair, per skin tone

How much of a flaw goes, in percent, on made-up people
(`core/photos/render/tests/portrait_hair.rs`); each flaw beside its twin without it.

| | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Stray hairs, dark | 65 | 65 | 65 | 65 | 65 | 65 | 65 | 65 | 65 | 65 |
| Stray hairs, fair | 57 | 57 | 57 | 57 | 57 | 57 | 57 | 57 | 57 | 57 |
| Grown-out roots | 62 | 62 | 62 | 62 | 62 | 62 | 62 | 61 | 61 | 61 |
| A wide parting in dark hair | 67 | 67 | 67 | 67 | 67 | 68 | 69 | – | – | – |
| Hairs on the neck | 68 | 68 | 68 | 68 | 68 | 68 | 68 | 68 | 67 | 66 |

A parting in dark hair on the three darkest tones was not measured: the skin there
is nearly as dark as the hair. A hair colour is within 3 degrees of the hue named, on
dark and on fair hair. Close curls and coils are not among the made-up people yet, so
nothing is known of them.

## Shape, and what is behind

On made-up faces alone, before a wall with door frames, a rail and tiles
(`core/photos/render/tests/portrait_shape.rs`). The same wall is drawn with nobody
before it, so what is truly there is known. At full strength, of the pixels that were
the person's and are the wall's now, those not as the wall is, in per cent:

| Tool | 1 | 4 | 7 | 10 |
| --- | --- | --- | --- | --- |
| Width, -100 | 3.1 | 3.0 | 4.5 | 4.3 |
| V shape, 100 | 9.5 | 7.7 | 14.3 | 14.1 |
| Head, -100 | 1.6 | 1.3 | 2.4 | 2.2 |
| Shorter, 100 | 4.1 | 4.3 | 6.8 | 11.0 |
| Lean, 100 | 2.1 | 1.4 | 1.6 | 1.8 |
| Waist, -100 | 0.3 | 0.0 | 0.0 | 0.0 |
| Arms, -100 | 4.3 | 3.3 | 2.8 | 2.6 |
| Thighs and calves, -100 | 3.6 | 3.6 | 3.6 | 3.6 |
| Legs, 100 | 1.7 | 1.2 | 0.9 | 0.9 |

- Ten pixels from the person and more, the wall is the same to the bit.
- **Weakest beside the neck**, where the strip is narrow and a frame or a tile's line
  runs along it: short pieces of a line can stand there. It is worse on dark tones
  here, as the neck is then as brown as the door's frame beside it. Where skin and
  wall have the same colour the outline is the model's own, and softer.
- On a film. How much what is said of a face jumps from one picture to the next, with
  the real models on a made-up face, in per cent of its size: still 0.17 and 0.38
  (tones 2 and 9), followed 0.05 and 0.09; moving 0.36 and 0.47, followed 0.26 and
  0.28. What comes free behind a swaying head that is made smaller, against each
  picture filled by itself: wrong 9.5 to 3.0 per cent of it (camera still) and 7.1 to
  3.6 (by hand), jumping from picture to picture 12.1 to 0.5 and 11.0 to 3.1, on tone
  2; tone 9 is alike. On a still face most tools change no more from picture to
  picture than the camera's own noise does; dark makeup on light skin up to twice as
  much. Only made-up films were tried.
- A video takes about 20 times its length to make on 4 cores: a picture of 1080 by 1920
  is drawn in 0.36 s with Auto, in 0.62 s with a narrower face and lipstick too, while
  the next ones are looked at (0.5 s for every second one).
- The body's tools were tried on one made-up body standing, seen from the front, in a
  shirt and trousers: not on somebody sitting, from the side, or in a skirt or coat.
- Somebody else in the photo is never copied from if they are set too; one nobody set
  anything for is not in the edit, and could be.
- Both sides alike: a face with one eye and brow higher, 30 to 35 per cent of the
  difference is left (tones 1, 5, 10).
- Speed, on a slow computer of four cores: 0.25 seconds on the screen's picture, 0.5
  to 0.8 on 11 megapixels.

## Finding, in the app

`app/photos/src/photos_portrait.rs`. The models are fetched once (31 MB), by a press
in the tab. Nobody is looked for until the tab, `photos.faces` or `photos.edit`
asks. What was found is in memory for the last two photos asked about: it goes as
the editor leaves the photo, as Hidden closes and as the app locks. It is stored
only inside an edit that is saved. An edit keeps whom it has: they are not looked
for again, on any device.

## For agents

```
photos.faces { id } -> { people: [{ person, face: { x, y, w, h }, body: { x, y, w, h } }] }
photos.edit  { id, portrait: [{ person: 1 | "all", auto?: 0-100, shape?: "Slim" | { name, much }, skin?: { smooth: 30 }, eyes?: { under: { left: 20 } },
               spots?: [[x, y, r]], conceal?: [{ r, at: [[x, y]] }], push?: [{ r, at }],
               dye?: [{ r, at, colour: "#8a4a2a", much: 1-100 }], points?: { chin: [across, down], "mouth.corner.left": null } }, { hold: [{ r, at }] }] }
```

Of a video, `photos.edit` takes `portrait` alone and answers `{ id, portrait }`: the new
one's id. It answers once the video is made. `preview` is its first picture.

What is painted takes a colour and a style too: `makeup: { lips: { much: 40, colour:
"#a8323e", style: "matt" } }`; on the command line `--makeup lips=40/#a8323e/matt`.
`look: { from: <id>, face?: 1, much?: 70 }` is the makeup in another photo the
program reaches, of the largest face unless one is named.
People are numbered from the left. Places are fractions of the photo as taken;
`r` of its width. What is not named stays; a slider at 0 or null is taken off; a
list takes the place of the one there. The answer has what each person is set to,
without what was found of them. On the command line each group is an option, as
names repeat between groups (`--eyes light=20`); `--smooth 30` is the skin's.

Each threat's test: what was found is stored only in the photo's own records and
goes with it, and Hidden photos are looked at by no program and by the editor only
while Hidden is open (`app/photos/src/e2e_portrait.rs`, and for a video
`e2e_portrait_film.rs`); a model with other bytes is
not kept (`photos_portrait.rs`) and not read (`core/photos/portrait/tests/models.rs`).

## How it is drawn

- A face is worked out on a grid of its own, 128 cells between the eyes whatever
  the photo's size, and only the change is brought back onto the photo. So the
  screen shows what is exported, and pores are never touched.
- Skin is the light it takes away: shading, melanin and blood apart (the idea:
  Tsumura and others, 2003). The same step looks alike on every tone.
- Shine is white light over the skin's own colour (the idea: Shafer, 1985): how
  much there is of it is worked out and taken off.
- A mole takes red light and a red spot hardly does: that tells them apart on any
  skin. Auto and smoothing leave moles as they are.
- A blemish is healed from the skin round it, its texture from beside it.

## Measured, per skin tone

On made-up faces in Monk's ten tones. Each flaw has a twin, the same face without
it; the number is how much of the way to its twin the tool brings a face, in
per cent (`core/photos/render/tests/portrait.rs`).

| Tool | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Blemishes, 100 | 84 | 84 | 84 | 84 | 85 | 85 | 86 | 85 | 85 | 86 |
| Spots found, of 9 | 8 | 8 | 8 | 8 | 8 | 8 | 8 | 8 | 7 | 7 |
| Moles taken for a spot, of 3 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Smooth 80, even 60 | 31 | 31 | 32 | 32 | 34 | 38 | 42 | 43 | 41 | 42 |
| Lines, 100 | 45 | 46 | 45 | 46 | 47 | 50 | 52 | 53 | 55 | 58 |
| Shine, 100 | 52 | 53 | 48 | 67 | 72 | 77 | 79 | 79 | 73 | 66 |
| Under the eyes, 100 | 46 | 46 | 46 | 46 | 46 | 47 | 48 | 50 | 52 | 54 |
| Red eyes, 100 | 72 | 72 | 72 | 72 | 72 | 72 | 72 | 72 | 72 | 72 |
| Veins in the eyes, 60 | 32 | 32 | 33 | 33 | 32 | 31 | 31 | 30 | 30 | 30 |
| Teeth, 50 | 47 | 47 | 48 | 48 | 48 | 49 | 48 | 47 | 47 | 46 |

- **Shine is weakest on the lightest tones**: there it is partly past the photo's
  own white, and what lay under it was never recorded.
- Pores after Smooth at 100: 1.02 to 1.11 times as strong as before.
- **One photo of a real person** so far: an older woman in Laos (Basile Morin,
  CC BY-SA 4.0), looked at and not measured. Real faces of every tone and age, and
  the comparison with Meitu by people who don't know which is which, are not done.
- Speed, on a slow computer of four cores: 0.2 seconds with one slider on a face
  252 pixels between the eyes, 0.4 with five tools.
