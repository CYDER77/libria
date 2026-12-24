# libria-gguf

Reads what a GGUF model file says of its model in its header: the metadata
and the list of tensors that come before the weights. Pure parsing, with no
input or output, so that one parser serves a file on disk, a file being
downloaded and ranges asked of a server.

## Reading a header

`read_header(prefix)` takes the first bytes of a file and answers one of:

- `HeaderReading::Facts`: what the header says, the domain's `HeaderFacts`
  (what the file is: a model, a companion of one or part of one; its
  architecture; whether it holds layers; its tensors' types; how many weights
  its layers hold, and their bytes; the least a whole file takes; the memory each token of a conversation takes, and how
  many it was trained to read; the sampling it recommends; its chat
  template). `HeaderFacts::refusal` then tells whether an engine can chat
  with it, and `HeaderFacts::memory_shortage` whether it can fit.
- `HeaderReading::MoreNeeded(n)`: the header goes on for `n` more bytes at
  least. Read them and ask again, with the prefix whole: nothing is kept
  between two calls. `n` counts only what is sure to follow, which may be a
  few bytes, so a caller does better to ask for more at once (twice what it
  has, for example). At the end of the file, this answer means that the file
  was cut short.
- `GgufError`: the bytes are not GGUF, of a version not known (2 and 3 are
  read), or damaged. A header longer than `MAX_HEADER_BYTES` (256 MiB) is
  said to be damaged, so that a made-up length cannot have a caller read
  without end.

A header takes from a few kilobytes to some 20 MB, most of it the
vocabulary. Read from 1 MiB and doubling, those of eight real models took 4
or 5 steps and 28 to 94 ms in a development build.

A tensor's type is given by its number: which ones an engine knows, and how
many bytes they take, is the engine's to say. So the least a whole file takes
is where its last tensor starts: a file cut inside that tensor cannot be told.
The bytes of every other tensor are those before the next one starts, so the
layers' real bits per weight are known without any table of types: only the
last tensor of the file is left out.

`read_conversation(prefix)` answers from the first kilobytes alone, for a
caller that will not read the whole header: what a token of a conversation
takes, and how many the model was trained to read, each `None` when the bytes
given do not say.

## Who uses it

- `libria-store`, for a file to import.
- `libria-llama-server`, for a file to load.
- `libria-hub`, for a file still on the hub, or being downloaded.

## Tests

Headers are made up with `test_support::GgufBytes`, behind the
`test-support` feature, which the crates above use for their own tests.
