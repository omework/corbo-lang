# Stage 124 — Compiler diagnostics and editor integration

## Diagnostic contract

The driver converts failures at the stage boundary where the source map and
the relevant identities are still available. Failed analysis stops all
dependent work. The CLI and the language server consume the same
[Diagnostic](../../compiler/src/diagnostics/mod.rs). No renderer runs a compiler pass.

| Family | Producer | Typical evidence |
| --- | --- | --- |
| E00xx | Command, package and source loading | Input path, manifest line, tool configuration |
| E01xx | Parser, CST and AST construction | Unexpected input, ambiguous span or checked insertion point |
| E02xx | Name and module resolution | Use, previous declaration, private definition or spelling candidate |
| E03xx | Declared types, generics, expressions, calls, bodies and send | Expected and actual types, member, parameter or declaration |
| E04xx | Ownership | Unavailable use, prior transfer, restitution destination or return contract |
| E05xx | Permission checks | Read restriction, immutable address or missing unchecked boundary |
| E06xx | Memory planning | Layout, storage lifetime or invalid configuration |
| E07xx | Constant evaluation | Failing operation, overflow or dependency cycle |
| E08xx | Executable backend and C++ generation | Entry point or unsupported lowering |
| E09xx | Native build | Tool, output path and available native compiler or linker output |

The [catalog](../../compiler/src/diagnostics/catalog.rs) defines stable identifiers and
explanations. Families identify the user-facing issue. A permission error can
be detected during resolution or ownership. The codes do not add a compiler
pass. The C++ emitter is infallible on accepted IR. Output I/O failures use
the driver file diagnostic. Machine diagnostics from external tools remain
tool output. Corboc does not invent a Corbo source span for those failures.

A report contains severity, stage, code, message, one primary label and any
related labels, notes and suggestions. Each source location carries its path,
span and shared source text when available. Line and column are one-based.
`start` and `end` are zero-based Unicode scalar offsets in a half-open range.
An insertion has equal endpoints. A filesystem-only error can lack source
text. JSON serializes coordinates and replacement text without embedding files.
The CLI sorts by file, location, code and message and removes duplicate reports.

- Syntax corrections originate from pending grammar terminals at the failed
  chart frontier. A bounded set of punctuation candidates is tried on a
  separate input in the parser stage. The first accepted correction is offered
  as an edit. The failed compilation never adopts the corrected tree.
- The resolver supplies its private failed namespace for visible spelling
  candidates. A single nearby spelling can produce a reviewable suggestion.
  It cannot commit a failed resolution table. Type analysis formats typed
  reasons while the private draft still has the relevant type identities.
- Each ownership engine keeps at most one recent named transfer site per label.
  A site includes its component path, operation and instruction cursor.
  An unrelated sibling field cannot explain an unavailable use. This is a
  diagnostic hint, not a history of all possible paths. The actual validation
  error comes from the existing engine. When possible, a retaining call also
  labels the original formal parameter. This data does not enter memory plans.
- Suggestions are `automatic`, `review` or `illustrative`. Only concrete edits
  can become editor actions. Automatic indicates a preferred action. Nothing
  edits a user's file on its own. A syntactically valid edit may still leave
  semantic errors.

## Temporary result storage across suspension

When a synchronous call returns an enum, its payload can occupy bytes inside
the call result. Extracting that payload with `?` can end the temporary result
while the extracted value still needs those bytes. The current planner can
reserve a field for the local in the Future yet still have the local bound
to the original call result outside the frame.

For example, given `fn make() Result<Item, i64>`, this body needs the
original storage when execution resumes.

```corbo
let item = make()?.return(1);
yield;
let n = item.n;
```

On this placement failure, `E0604` points to `item` in `item.n` and labels
`make()` and the suspension. The suggested split names the whole result so
the planner can reserve it in the Future and keep the payload at its original
offset.

```corbo
let result = make();
let item = result?.return(1);
yield;
let n = item.n;
```

The [planner](../../compiler/src/memory/planner.rs) collects this evidence
only after the persistence check fails. It matches the failed reservation to
a named variant payload at that suspension and verifies the initializer's
`?` operand against the call site. It selects a later resolved use of the
same symbol only when a compatible resumed instruction still binds that
symbol to the same storage. A same-spelled name in another scope cannot
supply that evidence. If the planner still requires the storage but finds
no later use, the call is the primary location. Unrelated placement failures
do not get this suggestion.

The CLI and LSP share a reviewable two-edit suggestion. It inserts a fresh
local and replaces only the call operand, preserving the existing binding
type and question-mark action. No edit is applied during compilation.
See the [compiler tests](../../tests/diagnostics.rs) and
[editor test](../../tests/lsp.rs) for `yield` and `.await` coverage.

## Ownership details

The validator saves the source binding on failure before discarding its
private label table. This lets permission and assignment errors name the
affected value or component and point back to its declaration. `E0412`
describes the actual destination state. When `:=` targets an initialized
variable the diagnostic explains how `=` replaces owned contents. Reversed
ranges get guidance about endpoint order.

For example, `struct Point { x:i64; y:i64; z:i64; new(){self.x=0;} }`
reports `E0414` at `new` with labels at `y` and `z`. Reading `self.y`
before assigning it instead reports `E0415` at the read. The CLI, JSON
and LSP related locations use the same [constructor completion
evidence](40-constructors.md#missing-initialization). These reports supply
guidance without inventing default field values or automatic edits.

## Import guidance

`E0201` can offer one edit per exact public name found in the
[source loader's index](54-package-driver.md). The index covers functions,
constants, enums and structs in the selected std and a direct `core` dependency.
Paths are sorted and deduplicated. Each edit inserts one `use` line at the
start of the source and preserves LF or CRLF. The CLI previews the new line.
JSON and LSP expose the same review-required edit. No candidate becomes
preferred just because it comes first. If exactly one visible struct defines
the accessible associated constant, the compiler can suggest qualifying it,
for example `Settings::FRAME_SIZE`.

An explicit import can name a public item in the wrong module. For
`use std::Mutex;`, `E0203` suggests replacing only `std::Mutex` with
`std::sync::Mutex`. The loader keeps explicit item names from the root
package eligible for the same public index. The diagnostic only considers
exact names in the requested package, either std or a direct core dependency.
With several candidates it offers separate choices in stable path order.
The resolver still rejects the original program.

The CLI, JSON and LSP share these suggestions. A whole path matching the
source text gets a reviewable edit. A grouped leaf such as `Mutex` in
`use std::{Vector, Mutex};` gets guidance to import the item separately.
That preserves sibling imports and their shared prefix. When a candidate
exists, unresolved uses of the same name in the same module appear as
related locations on the failed import. Without a verified public candidate,
the original diagnostics remain available.

In a fixture where `sync::asyn` only imports `Mutex` privately, `E0204`
identifies that private import. The shipped `std::sync::asyn` now declares
its own public `Mutex`. The [report builder](../../compiler/src/diagnostics/stages/resolution.rs)
uses the failed pass's private resolution table to find the original public
declaration. It checks package visibility, suggests `use std::sync::Mutex;`
and labels declared type restrictions when available. Subsequent unresolved
uses of that rejected import in the same module appear as related locations.
The suggestion is guidance because changing a grouped import can affect other
names. Correcting a path does not guarantee the supplied type arguments satisfy
the declaration. The failed pass publishes no bindings.

See [package fixtures](../../compiler/src/package/tests.rs), [CLI and native tests](../../tests/packages.rs)
and [LSP tests](../../tests/lsp.rs) for ambiguous paths, private and malformed
candidates, applying an edit, and navigation to a default variant.

## Command line

`corboc check`, `build` and `emit-cpp` show source excerpts, primary carets,
secondary underlines and help on stderr. Terminal color respects `NO_COLOR`
and `TERM=dumb`. `--error-format json` emits one array on stderr per attempt,
including `[]` on success. Watch mode emits one array per rebuild. C++ output
on stdout remains available to other tools. `corboc explain E0401` works
without a project or a compilation.

## Editor lifecycle

`corboc lsp [--stdio] [--stdlib-dir DIR] [--target OS-ARCH]` runs a
[JSON-RPC server](../../compiler/src/driver/lsp/mod.rs) on stdin/stdout. Frames have
a byte-counted Content-Length and a 32 MiB body limit. A reader thread queues
messages while one compiler owner advances projects. An edit supersedes any
pending stage for that revision. An already running pass finishes before the
next message is applied. Diagnostic publications for open files carry the
document version. Old or repeated change versions are ignored.

Open `.crb` and `.corbo` file URIs supply unsaved text, even for a missing leaf
in an existing directory. Incremental changes are applied in order using
zero-based UTF-16 positions. Open files under a package's `src` use the
whole package. Standalone files have independent projects. The loader merges
overlays before parsing. Unchanged files can reuse a pre-registration syntax
tree by exact path and text. Every new Program assigns its own identities.
Closing a document removes its overlay and clears obsolete reports. A watched
file notification refreshes package discovery. Manifests are read from disk.

The CLI and server use the same [driver](../../compiler/src/driver/mod.rs). Server
scheduling pauses that driver between stages.

1. Prepare the graph, parse sources, build ASTs and register Program after
   45 ms of inactivity. A save starts preparation immediately.
2. Run resolution after another 80 ms, then type analysis.
3. After another 280 ms, continue through ownership, memory and constants.
   Editor requests can advance pending work immediately. The server never
   invokes native compilation, executes a user's program or runs CMake.
   Normal package loading can resolve Git dependencies. Use trusted workspaces.

The [index](../../compiler/src/driver/lsp/index.rs) uses declaration names, resolved
symbols, typed members and assignment projections. It supplies hover, definition,
references, lexical and member completion, prepare-rename, project rename and
full semantic tokens. A failed parse may use the previous successful lexical
scope for completion when the prefix still matches. Other requests never use
the previous revision for navigation or edits. Quick fixes require the
diagnostic's source text to match the current buffer. Clients advertising
documentChanges receive versioned workspace edits.

Rename is scoped to resolved project occurrences. It rejects reserved names,
visible conflicts and edits outside the project. It does not update arbitrary
native source, uncompiled target sections or external consumers. Inspect the
edit preview for public API changes. Syntax failures can suppress semantic
features. Semantic passes are package-wide on a changed revision. There is
no persistent semantic cache, background native build or interrupt inside a
running compiler pass.

## Verification

Run `cargo test --locked --test diagnostics --test lsp` for source-driven CLI
and protocol tests, then `cargo test --locked` for normal integration and
native regression tests. The editor client lives in `corbo-lang/ide/vscode`.
Run `npm ci`, `npm test` and `node test/live.cjs /absolute/path/to/corboc`
there to exercise the protocol through the client's JSON-RPC library.
