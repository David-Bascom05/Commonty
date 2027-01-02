# Selecting and Remove in Photos: what is built

The specs are in photos.md ("Selecting: the spec", "Remove: the spec"). This page
says what is built, what was measured and what is left.

## The parts

- `core/photos/select`: what a selection is and every way to make one. `Finder`
  is what a model stands behind; `Plain` needs none and goes by colour.
  `letters` is for a line of text: of its four corners it makes a mask of the
  letters alone, so that little has to be made up behind them. It is not joined
  to a screen or command yet: where the lines are comes from Photos' reader of
  text. OWLv2 was tried for that and finds blocks, not lines: with them a board's
  frame and a bat went too.
  `matte.rs` settles how much of each pixel at an edge is the thing (closed-form
  matting, Levin and others 2008), and looks further out where the edge is ragged, as
  hair is. `wire` follows a thin line from a tap, past short gaps, without a model.
- `core/photos/look`: two models as one `Finder`, run by `core/ai/engine`. SAM 2.1
  knows where a thing ends, tiny unless the person picks a larger one. OWLv2 base knows where what words name is, a box
  each, for words and the ready ones (`words.rs`).
- `core/photos/remove`: `fill` makes up what was behind a selection, `shadow` finds the
  shadow a thing throws, `Gone` is that as an edit keeps it, `behind` changes what
  is behind a subject and `alone` gives the subject by itself.
  `clear` makes a blurred photo clearer: it measures how wide edges are spread and
  puts the light back (Richardson 1972, Lucy 1974), never lighter or darker than the
  photo is right beside it, and not where there is only noise. So no face is made up.
- `core/photos/render/src/remove.rs`: the tool `remove` of the edit, its stage and
  what `photos.edit` takes. What is taken out reaches a little past the
  selection's edge, so that no outline stays.
- `core/photos/render/src/sharper.rs`: the tool `sharper`; how blurred the photo is is
  measured once and kept in the edit.
- `core/photos/render/src/background.rs`: the tool `background` of the edit, and the
  cut-out.
- `app/photos/src/photos_select.rs`: the selections of this sitting, for the window
  and for programs, and the model's file.
- `app/web/screens/photos/remove.js`, the Remove tab, and `picked.js`, a selection
  drawn on the photo, for every tab that selects.

## How it behaves

- A selection is held in memory until the app locks. It belongs to who made it
  and to its photo: another program, the window or another photo is refused it.
  At most 32 are held, the oldest go first.
- A tap on a wire, a rope or a mast gives that line first, unless the model is sure of
  something else there (0.85 or more); then the line is the next tap's.
- `photos.select` only reads. It answers with the selection's id and the photo
  with the selection drawn on it. Hidden photos and Trash are left out, also
  while Hidden is open. Taking something out needs the leave to edit.
- A thing's shadow is looked for by a rule: ground at its foot that is darker than
  the ground round it by the same in every colour. It is shown in its own colour
  and goes with the thing, unless the person presses *Shadow* or a program says
  `shadow: false`. It is no part of the selection itself, so masks are without it.
- Background keeps in the edit who stays (a mask, 4 to 10 KB) and one way to change
  the rest: a blur, a colour, or another photo. The blur grows from the subject's
  feet to the horizon, as it does on level ground, whose height is guessed from
  the subject; where the feet are not in the photo it is the same everywhere.
  There is no depth model, so a thing that stands up beside the subject is
  blurred by where in the photo it is, not by how far away it is.
- The other photo is kept in the edit itself, in 110 KB at most, as an edit holds
  256 KB: on a large export it is softer than the subject. A program can name
  one; the tab cannot yet.
- A cut-out is as large as the original, a new photo beside it. A hidden photo's
  is refused, as it would stand outside Hidden.
- Which size of SAM 2.1 selects is picked in Photos' Settings, for that device alone.
  The middle one is offered from 4 GB of memory, the large one from 8; on macOS and
  Windows all three are, as the memory is not read there yet. The size before goes on
  selecting until the new one is here, and is then deleted.
- A box drawn with *Tap* is round one thing. The tool *Box* takes each thing in it. A line
  round a thing counts as 15 % wider than drawn, so that no ear or foot is cut off.
- The model is fetched once the person asks for it in the tab, and opened only
  when its bytes match the hash in the code. Without it, and on phones, things
  are told apart by colour, and words are refused and not guessed. The model
  for words is four times as large and fetched by itself, from *Find*.
- Words and the ready ones are shown selected and counted, and change nothing.
  A tap takes one find off or puts it back. Several names go with commas.
  The model knows English only. Words written in the photo are never read:
  a find is named by what was asked.
- People are asked for by four names at once (person, man, woman, child).
  *People behind* are those less than 0.6 as high as the largest whose feet are
  not lower in the photo; whatever is in front is then cut out of them. The
  subject is the people in front, else the animals, else the thing that is
  large, near the middle and surely a thing. Both are rules, not a model.
- An edit keeps where each pixel was copied from, never a picture: 3 to 17 KB for
  a thing. An app that cannot draw the tool does not show the photo.

## Monty in the editor

Five actions in `core/photos/monty/src/editor.rs`: select, take out, background,
sharper, lighter or darker. They are there only while a photo is open in the editor,
and never for one in Hidden or Trash.

- A plain request in English or Chinese ("take out the people behind us", "亮一点")
  is understood by `heard`, with no model, and goes to nobody. What `heard` is not
  sure of goes to whoever answers as Monty; of those only a provider's model can pick
  an action today, and it is told the action's name and words, never the photo.
- The editor lends him its tools through `monty.hands` (`lent.js`). He presses the
  tab, so what he sets is seen there and is one step for Undo. Nothing is saved.
- What is to be taken out is only selected. Remove is the person's own press.
- A turn that read somebody else's words asks with a card first.
- Left, each waiting for its tool: warmer and the other sliders, straighten, looks,
  "like the last one", "do this to all of them".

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
| Reading a photo for words, once, 768 wide | 2.0 to 4.6 s |
| Words after that | 0.05 to 0.1 s for a find, 1.2 s for 19 people |
| Taking out a person | 0.3 s |
| A spot | 10 to 19 ms |
| Looking for a shadow | 3 to 40 ms |
| The background blurred, 640 wide / 4000 wide | 0.1 to 0.4 s / 2.6 to 3.1 s |
| A colour or another photo behind, 640 wide | 0.06 to 0.14 s |

**Edges and wires** were measured on pictures made for it, 1200 by 900: openly licensed
photos with hair, a wire or a box drawn over them, so that each pixel's true part is known.
Six of each. How far off the pixels at the edge are, 0 to 1:

| | as the model says it | a guided filter (before) | matting (now) |
| --- | --- | --- | --- |
| a box | 0.59 | 0.34 | 0.09 |
| hair | 0.54 | 0.53 | 0.47 |

The hair stands before busy pictures of food, which is harder than most photos are. A dog's
fur against a street was looked at and is clean. The strands are found where the model
marks the hair at all. A plain edge takes about 80 ms, hair 0.3 to 0.5 s.

Of 36 taps on the drawn wires 32 found the wire, about three quarters of its length;
growing outwards from the tap, as a spot is found, found 14. On two real photos five taps on wires
and posts found what they were on. Of 100 taps on other things 4 took something for a line,
one of them a bamboo cane.

**The sizes of SAM 2.1**, on the same 100 things (LVIS, kinds a to c), at least 0.9 alike, in %.
Measured with Meta's code; `core/ai/engine` gives the same answers in its tests.

| | tiny, 156 MB | small, 184 MB | base+, 324 MB | large, 898 MB |
| --- | --- | --- | --- | --- |
| one tap | 41 | 44 | 45 | 54 |
| within two touches | 61 | 70 | 70 | 72 |
| within three | 74 | 76 | 79 | 80 |
| an exact box | 70 | 75 | 74 | 73 |
| a box 5 % off | 63 | 68 | 68 | 68 |
| a loose box | 57 | 59 | 61 | 67 |
| a loose box and two taps | 75 | 77 | 78 | 81 |
| reading a photo here, 4 cores | 2.4 s | not run | 5.0 s | 11.4 s |
| memory for that | 0.6 GB | not run | 0.8 GB | 1.4 GB |

**By kind**, on 100 others, 20 of each kind, at least 0.9 alike, in % (one tap / within three touches):

| | tiny | base+ | large |
| --- | --- | --- | --- |
| people | 30 / 75 | 40 / 80 | 70 / 85 |
| cats and dogs | 75 / 90 | 70 / 85 | 85 / 85 |
| cars | 60 / 70 | 55 / 90 | 70 / 90 |
| signs | 50 / 85 | 40 / 90 | 55 / 95 |
| horses and birds | 50 / 70 | 65 / 70 | 80 / 85 |
| all | 53 / 78 | 54 / 83 | 72 / 88 |

With 20 of a kind one thing is 5 %, so small differences say nothing. With a fourth touch the
large one reaches 90 %, tiny 86 %.

So nine in ten is not met with one tap by any size; the large one comes near it in three
touches on everyday things. A box drawn well does more in one go than any size does for a
tap. Looking a second time at the part of the photo round the tap gave nothing.
Two sets of outlines drawn by people (COCO and LVIS) of the same things are 0.9 alike for only
about half of them, so nine in ten is out of reach of this way of measuring; many of the
misses look right.

On 43 things outlined by people the shadow rule marked ground beside 9: in 7 a
shadow or the shade under it, in 2 something else dark (a bench by a backpack,
the trees behind a bird). Some shadows were missed, mostly on rough ground. How
many was not counted.

**Reflections** in water or on a wet floor go with the thing as its shadow does, and are
left with it (`core/photos/remove/src/reflection.rs`): what is below its foot has to be
light and dark as the thing is upside down, and the thing's outline has to be seen there.
Of about ten clear ones in 24 photos of COCO the rule finds 5, and of 422 other things it
saw one that was none. 15 to 30 ms. Ones broken by waves, seen from the side, or in a
mirror on a wall are not found.

Words, on things outlined by people (LVIS, and COCO for people): of 319 things
81 % were found, 62 % of the finds were right, and a word that names nothing in
the photo found something in 4 % of 268 cases. Of 82 people 79 % were found, 81 %
of the finds were right. For 50 words the whole selection was 0.68 alike on
average, 0.9 or more in 22 %. Given the right box, the outline is 0.9 or more
alike in 55 % of 324 things and 0.75 or more in 89 %. At 960 wide words are as good
(0.69) and take twice as long; at 640 they are worse (0.63). Grounding DINO tiny
(0.57) and SigLIP 2 over SAM's pieces (0.32) were tried and are worse. One person
may be found as two halves: the selection is right and the count one too high.
The ready ones were looked at on 12 photos, not measured; the sky and people
behind too.

The spec's bar for selecting (nine of ten) is not met by this model. The larger
sizes and the kinds are below.

**Colours.** The model of words hardly tells them apart, so a name that begins with one
("the red car") has its finds looked at pixel by pixel (`core/photos/look/src/colour.rs`),
and only those of that colour stay; none where none has it. Looked at with 36 names on
12 photos: before, all four frisbees were "the yellow frisbee", now one is. Not found
were a dark brown car in shade, a white cake, red shoes on a small figure, and the
second of two red cups. Two colours in one name are not looked at.

**Sharper** was measured on eight openly licensed photos, blurred by 1.5 to 4 pixels,
with and without noise: how wide the blur is was found to within a fifth or so from
2.5 pixels up, and what came out was 0.6 to 4 dB nearer to the photo as it was. Of the
same photos unblurred seven were left alone; the eighth is a little soft by itself.
At 1.5 pixels one of the eight was taken for clear. A photo of 12 megapixels takes
1.1 to 1.9 s on four cores. Blur from a moving hand is not mended, and small photos
are not made larger.

No model that sharpens passed: the weights of Real-ESRGAN are BSD-3, but they were
trained on DIV2K, which is for research only; SwinIR and Swin2SR name the same kind of
sets. So nothing is made up, and a better tool can come as the tool's version 2.

**A model for large places** is not there. LaMa's code and weights are Apache-2.0, but
they were trained on Places2, whose terms are not confirmed to allow this. FLUX.2 klein
4B is Apache-2.0 too; what it was trained on is not said, it needs a graphics card and
a runtime `core/ai` does not have, and it was not tried. The way to the person's own
computer is not on this branch either. Until both are there every fill is made of the
photo's own pixels, and nothing is made up.

## Our own copy of the models

The app fetches them from Meta and Hugging Face by hash. For a release of this repository
of their own (as `translate-models-1` is), unchanged files and the licences they come with.
Nothing is published; once it is, only the addresses in the code change.

| File | Bytes | SHA-256 |
| --- | --- | --- |
| sam2.1_hiera_tiny.pt | 156,008,466 | 7402e0d864fa82708a20fbd15bc84245c2f26dff0eb43a4b5b93452deb34be69 |
| sam2.1_hiera_base_plus.pt | 323,606,802 | a2345aede8715ab1d5d31b4a509fb160c5a4af1970f199d9054ccfb746c004c5 |
| sam2.1_hiera_large.pt | 898,083,611 | 2647878d5dfa5098f2f8649825738a9345572bae2d4350a2468587ece47dd318 |
| owlv2-base-patch16-ensemble.safetensors | 619,918,824 | e1e130b9e404cf91a75ad45644c1da9d7fa5284085eecc864266a6923efb99e7 |
| owlv2-merges.txt | 524,619 | 9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a |
| sam2-LICENSE.txt (Apache-2.0) | 11,357 | c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4 |
| owlv2-LICENSE.txt (Apache-2.0) | 13,058 | 432767cf806376886597e538ec4cf603335b9baa46fb9ef6466a12fd9c8a92dc |
| clip-LICENSE.txt (MIT, for the word pieces) | 1,064 | 987e63b32f6c89ff5160e429458a872ff048e6860b590a3912e938f9da8f14db |

## Left

Text: selecting it is built (`core/photos/select/src/texted.rs`), and answers once the
reader of #2579 is joined, in two lines of `app/photos/src/photos_select.rs`; words in other languages than English;
sharpening by a model; a depth model; a model for large places, here and on the person's
computer; the note in an export's details. Large fills on grass are
flatter than the grass round them.
