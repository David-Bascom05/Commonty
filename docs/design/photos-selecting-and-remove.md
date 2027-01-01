# Selecting and Remove in Photos: what is built

The specs are in photos.md ("Selecting: the spec", "Remove: the spec"). This page
says what is built, what was measured and what is left.

## The parts

- `core/photos/select`: what a selection is and every way to make one. `Finder`
  is what a model stands behind; `Plain` needs none and goes by colour.
- `core/photos/look`: SAM 2.1 tiny as a `Finder`, run by `core/ai/engine`.
- `core/photos/remove`: `spot` finds dust or a wire at a tap, `fill` makes up what
  was behind a selection, `shadow` finds the shadow a thing throws, `Gone` is that as an edit keeps it.
- `core/photos/render/src/remove.rs`: the tool `remove` of the edit, its stage and
  what `photos.edit` takes. What is taken out reaches a little past the
  selection's edge, so that no outline stays.
- `app/photos/src/photos_select.rs`: the selections of this sitting, for the window
  and for programs, and the model's file.
- `app/web/screens/photos/remove.js`, the Remove tab, and `picked.js`, a selection
  drawn on the photo, for every tab that selects.

## How it behaves

- A selection is held in memory until the app locks. It belongs to who made it
  and to its photo: another program, the window or another photo is refused it.
  At most 32 are held, the oldest go first.
- `photos.select` only reads. It answers with the selection's id and the photo
  with the selection drawn on it. Hidden photos and Trash are left out, also
  while Hidden is open. Taking something out needs the leave to edit.
- A thing's shadow is looked for by a rule: ground at its foot that is darker than
  the ground round it by the same in every colour. It is shown in its own colour
  and goes with the thing, unless the person presses *Shadow* or a program says
  `shadow: false`. It is no part of the selection itself, so masks are without it.
- The model is fetched once the person asks for it in the tab, and opened only
  when its bytes match the hash in the code. Without it, and on phones, things
  are told apart by colour, and words are refused and not guessed.
- An edit keeps where each pixel was copied from, never a picture: 3 to 17 KB for
  a thing. An app that cannot draw the tool does not show the photo.

## Measured

On 4 cores of a server, photos 640 wide from COCO and LVIS under CC BY.

| What | Result |
| --- | --- |
| Selecting, one tap, at least 0.9 alike (100 things) | 41 % |
| the best of the three answers to one tap | 56 % |
| within 3 touches | 74 % |
| Reading a photo, once | 2.7 s alone, 4 to 5 s beside other work |
| A tap after that, mask and all | 80 to 98 ms |
| A box | 2.4 s |
| Taking out a person | 0.3 s |
| A spot | 10 to 19 ms |
| Looking for a shadow | 3 to 40 ms |

On 43 things outlined by people the shadow rule marked ground beside 9: in 7 a
shadow or the shade under it, in 2 something else dark (a bench by a backpack,
the trees behind a bird). Some shadows were missed, mostly on rough ground. How
many was not counted.

The spec's bar for selecting (nine of ten) is not met by this model. It was not
measured by kind (people, hair, cars, wires, signs, pets).

## Left

Reflections; the ready ones and words; people behind; text; the
background; sharper; a model for large places, here and on the person's
computer; the note in an export's details; Monty. Large fills on grass are
flatter than the grass round them.
