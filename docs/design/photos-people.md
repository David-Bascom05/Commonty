# Photos: People, as built

The spec is photos.md, "People: the spec". This says what is built of it, what was measured, and what is open.

## The engine: networks that look at a picture

One runner for small networks, in `core/ai/engine`, for People and for whoever else needs one:

- `graph.rs`: what a network is, apart from any file: its steps in ONNX's words, its numbers, its inputs and outputs.
- `onnx.rs`: reads an ONNX file into that. Another format (MediaPipe's `.tflite`) needs a reader like it and
  nothing else.
- `net.rs`: checks a network and runs it. `Net::open(graph, shape, threads, stop)`, then `run(&numbers)`. `shape` makes
  it ready for a picture of another size: the weights stay, and memory and work are bounded anew. `stop` is a flag: set, it
  ends a run under way, which then gives none.
- `native/shim_net.cpp`: the steps as a graph of ggml, the library that is there already, on the processor.

A maker's own file is fetched by its hash and read as it is: nothing is converted or kept by us.

**Steps it knows**: Conv (whole or each channel by itself, strides, padding, dilation), BatchNormalization,
InstanceNormalization, PRelu, Relu, Sigmoid, HardSigmoid, Clip, Softmax, Add, Sub, Mul, Div, Pow (of 2), Sqrt, the five
steps that are a GELU, ReduceSum, ReduceMean, MaxPool, AveragePool, GlobalAveragePool, Resize (up by whole numbers: nearest, or linear by half pixels), ConvTranspose (a kernel as
large as its stride), DepthToSpace, Pad, Reshape, Flatten, Transpose, Concat, Slice, Squeeze, Unsqueeze, Gemm, MatMul (also of
two things made), and sums of shapes. Any other is
refused by its name. A new one goes into `net.rs` (what it takes and makes) and, if ggml must do it, the shim.

**Why convolutions of our own in ggml's graph.** Middle of nine runs, 4-core cloud computer:

| Network | ours, 1 thread | ggml's, 1 thread | ours, 4 threads | ggml's, 4 threads |
| --- | --- | --- | --- | --- |
| SFace, 112 × 112 | 39 ms | 78 ms | 18 ms | 27 ms |
| AuraFace, 112 × 112 | 509 ms | 615 ms | 208 ms | 213 ms |
| FaceDetector-medium, 640 × 640 | 167 ms | 447 ms | 65 ms | 180 ms |
| Face Mesh V2, 256 × 256 | 19 ms | 68 ms | 12 ms | 25 ms |

ggml's are its `ggml_conv_2d_direct` and `ggml_conv_2d_dw_direct`. Since then six kernels are reckoned at once instead of four,
a kernel of one channel in one pass, and no number is looked for by dividing: the processor's time for twenty runs is 0.79 to
0.94 of what it was, the most for large pictures.

**The same answers as ONNX Runtime** for the same input, within a thousandth of the numbers' usual size (a test, on
six makers' files; the two that read text also after a picture of another size).

| Threat | Met by | Test (`tests/net.rs`) |
| --- | --- | --- |
| A file cut short or changed reads past its end or never ends | every length is held against the bytes there | `a_file_cut_short_or_with_bytes_changed_is_refused_or_still_ends` |
| A small file asks for huge memory or endless work | both are summed up before any room is made | `a_file_that_asks_for_too_much_is_refused_before_any_room_is_made` |
| A file brings code, or names another file | only the steps above; functions, graphs inside a step and numbers kept elsewhere are refused | `nothing_in_a_file_is_run_and_nothing_outside_it_is_read` |

**On a phone.** Android's app has this runner (64-bit ARM, and the emulator's x86-64) and the ggml it needs, without
speech and language: `COMMONTY_NETS_ONLY` in `native/CMakeLists.txt`, asked for by `build.rs`. It adds 1.2 MB to the app's
library, 0.5 MB of it packed (a small library with and without it, built as a release is). A TV of 32 bits has
none, and says so. `nix build .#android-nets` builds the tests for the phone with the app's own NDK and Rust and runs them
on its processor by qemu: the four makers' files give the numbers they give on a computer.

An iPhone can take the same way: `build.rs` needs Apple's compiler and system named to CMake there, as `android()` does for
the NDK, and nothing else. Until then it has none, and says so.

**Open**: how fast it is on a real phone (qemu says nothing about that).

## The models, and one interface to them

`core/ai/faces` knows pictures and numbers, never a name. Whoever asks knows only `Faces`: `look(picture)` gives each
face's place, how sure it is, how clear, and its numbers; `likeness()` says from where on two are one person, and
below where they are not; `id()` is the model's hash, without which its numbers are never kept.

- **The default is AuraFace.** The list (`models.rs`) has SFace besides, which is smaller and about four times as fast.
- **A file of the person's own**: an ONNX network that turns a face, 112 by 112, into 32 to 2,048 numbers. How it wants
  its colours is told from how it begins; a maker may write it and the likeness into the file (`own.rs`). Where the
  likeness is not said, `likeness()` is `None`: it is to be measured on the person's photos.
- **Finding alone** is `Finder`, for who draws on faces (Portrait): all 478 points in the photo's pixels, past its edge
  too, the square round the face cut again until it rests. It opens no model that compares.
- A face is found by FaceDetector, its eyes, nose and mouth by Face Mesh; turned upright by these, it goes to the
  model that compares.

**In a process of its own** (`core/ai/device`, `Turn::faces` and `Turn::look`). It reads its files and then shuts
itself in (`shut.rs`, Linux): no file, no connection, no other program, 4 GB at most. Only then is a byte of a model
taken apart. Another model is another process.

| Threat | Met by | Test |
| --- | --- | --- |
| A person's own file is made to do harm | the process is shut in first | `what_was_open_is_read_and_nothing_else_opens`, `with_a_model_in_it_the_process_reaches_no_file_no_net_and_no_other_program` |
| A broken one takes the app with it | it ends its process alone, and the next starts another | `a_broken_file_is_said_and_the_next_model_works` |
| A lock leaves pictures in memory | the process is ended, and a picture never starts one | `faces_are_found_in_a_process_that_ends_when_it_is_told_to` |

## The test that picked the default

Openly licensed or public-domain pictures of 425 public figures: astronauts (NASA) and office holders (Wikimedia
Commons). 804 pictures name the person in their title and have one main face; 203 were set aside (below), and 601 of
179 people remained: 944 pairs of one person, 179,356 of two. Tone is measured from the cheek's pixels (ITA), age from the birth date and the picture's.

Share of a person's pairs found, each person counted once, where one pair in 10,000 of two people is taken for one.
In brackets, where 95 of 100 draws of other people would lie:

| Tone | People | AuraFace | SFace |
| --- | --- | --- | --- |
| light | 52 | 0.90 (0.83-0.95) | 0.91 (0.85-0.96) |
| medium | 46 | 0.87 (0.79-0.94) | 0.86 (0.77-0.93) |
| tan | 35 | 0.81 (0.70-0.89) | 0.86 (0.78-0.93) |
| brown | 36 | 0.81 (0.71-0.90) | 0.79 (0.69-0.88) |
| dark | 8 | 0.79 (0.62-0.94) | 0.70 (0.51-0.89) |

| Age | Pairs | AuraFace | SFace |
| --- | --- | --- | --- |
| 30 to 44 | 427 | 0.86 | 0.85 |
| 45 to 59 | 309 | 0.83 | 0.84 |
| 60 and over | 47 | 0.89 | 0.89 |

On all pairs both find 0.83. AuraFace does better on dark skin (0.09 more, 0.02 to 0.19) and in no group surely worse.

**What this does not show.** Only eight people have dark skin, none is a child and three are under 30. Names come from
the pictures' titles; 203 pictures that both models found unlike the person's others were set aside, some of them
surely hard pictures of the right person, so the shares are a little too good for both. Sony's FHIBE, made for this,
needs an account and an agreement, so it was not used.

**Speed**, 4 cores, a picture of 1,600 pixels with its faces, one thread each: SFace 0.2 s, AuraFace 0.8 to 0.9 s with
four pictures at a time. As the app does it, one picture after another with four threads: 0.06 s without a face, with one
0.27 s (AuraFace) or 0.09 s (SFace), and 0.2 s or 0.03 s for each face more. So 20,000 photos with one face each take an hour and a half, or half an
hour, on a rented 4-core computer without a graphics card.

## Groups, and what the person says

`core/photos/people` has no I/O and knows no model: it is given numbers, places and times.

- **`group`**, in two passes. First each face, the clearest first, joins the group it is surely of, or begins one; then
  the likest two groups become one, by the mean likeness of all faces of one to all of the other, until none are like
  enough. So no chain of neighbours makes two people one. Where neighbouring years alone are more alike, they count: a
  child of four is like itself at five. Over five years and more only a sure mean joins two; less is a question.
- Two faces in one photo are two people. Unclear faces begin no group and teach none anything.
- Within one event a face that is turned away is known by its clothes, where nobody else there wears the like.
- **`said`** is one record for each person: name, hidden, cover, which faces are theirs or are not, who is somebody else,
  and whom they were joined into. Each word is about a photo and a place in it, and has its time; two devices' records are
  joined word by word. Joined people stay two records, so that it can be taken back.
- A group has no id and is stored nowhere. It is worked out from the numbers and from what was said, so a change of model
  has nothing to carry over.
- A person of whom the user said that unlike faces are theirs has several looks, never the mean of them.

Measured on the pictures of the test above, with every other face in them as strangers (2,536 faces):

| Names taken from | People with 3 photos or more | In one group, AuraFace | SFace | In another's group |
| --- | --- | --- | --- | --- |
| the 601 pictures the test kept | 104 | 0.94 | 0.93 | 0 |
| all 804 titles, as they stand | 119 | 0.82 | 0.81 | 13 of 682 |

The truth lies between. The first leaves out pictures that were like none of their person's others, so it flatters. In the
second eight of the 13 have a title of an event or of several people (a funeral, a wreath laid for somebody), so the name
is wrong there and not the group; the other five may be real mistakes. **So nine of ten in one group, and fewer than one
in 200 wrong, is not proven yet**: that takes a set of photos whose people were named by hand.

20,000 made-up faces take 2.2 s on one thread.

## In the app

- **Stored** (`core/photos/store/src/people.rs`): `photos/people/<id>`, a record for each person;
  `photos/faces/<the model's hash>/<month>`, the numbers, places and clothes' colours of the faces in a month's photos;
  `photos/faces/model`, the model in use, the one that follows it, and what a file of one's own is called. Sealed as all
  of Photos is, and read by no album, link or export.
- **Shown** (`photos_people.rs`): worked out when the page is first opened, kept in memory until the lock, and again
  behind the window when something changed. A word said is shown at once.
- **The model on the device** (`photos_people_model.rs`; Linux, and phones of 64 bits): its three files are fetched by hash behind the
  window (`core/ai/runtime/src/bring.rs`), go on where they stopped, and wait while the network costs money. `eyes` gives
  the runner what looks, and ends the process when the runner lets it go. Only the files of the model in use and the next
  stay on the disk.
- **A file of one's own** is copied in by its hash and opened in the model's process; only one that compares faces is
  chosen. It stays on the device where it was given: the others show its groups, and do not look themselves.
- **On a phone** the networks run within the app, as there is no second process of it to be had. So only Commonty's own
  files are opened there, each checked by its hash, and a lock ends a look midway. AuraFace takes half a gigabyte of
  memory while it looks (SFace a third of that), so a phone with less than 4 GB, and a TV, only shows what others found.
- **The look** (`photos_people_look.rs`) is a step for Photos' one background runner, not a runner. It says which photos
  it still wants, the newest first, takes each one's screen picture, and keeps what it made 64 photos at a time.
- **Another model**: its numbers are kept beside those in use. When it has seen every photo it takes over and the old
  ones are deleted. Numbers of two models are never in one record.
- **Likeness of a file that does not say it** (`group::measured`): two faces in one photo are two people, so the photos
  with several people say how alike strangers are. From their middle and spread, 2.3 spreads up may be one person and 3.5
  surely are. With fewer than 300 such pairs only what would be one person for any model is joined, and the rest asked.
- A person is a view of the timeline, `person/<key>`. Search finds names with everything else, and two people together.
- **Programs** get names and whose photos are whose only with "Names of people" ticked as they are let into Photos, and
  only of the albums they were given. Never a number, a place in a picture or a hidden person.

| Threat | Test |
| --- | --- |
| Numbers left when a photo is hidden, in Trash or gone | `photos_a_hidden_or_deleted_photo_is_with_nobody_and_its_numbers_go` |
| Numbers left after the switch is off | `photos_another_model_keeps_every_name_and_the_switch_takes_every_number` |
| A name lost by a change of model | the same |
| A name lost by two devices at once | `photos_what_two_devices_say_of_people_at_once_is_all_kept` |
| A program reads names without leave | `photos_a_program_has_names_only_with_leave_and_never_numbers` |
| A hidden person is named somewhere | `photos_a_hidden_person_is_named_nowhere_and_their_photos_stay` |
| A face that was blurred or drawn over is seen in a circle | `photos_a_face_that_was_covered_is_in_no_circle` |
| A file of one's own that is broken or no model | `a_file_that_is_no_model_is_said_and_changes_nothing` |
| A lock leaves a picture with the model | `a_file_of_ones_own_looks_and_a_lock_ends_it_with_the_picture` |
| Another file comes from the address of a listed one | `photos_peoples_model_waits_for_wifi_and_is_only_the_file_the_list_names` |
| A phone's look goes on after a lock, or opens a file nobody vouches for | `what_looks_within_the_app_ends_with_the_lock_and_opens_no_file_of_ones_own` |

**Not built**: looking on macOS, Windows and the iPhone, which show what another device found. The runner that calls the
step is the search's.
