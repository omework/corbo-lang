# Corbo

[Français](README-fr.md) · [Standard library](stdlib/README.md) · [Source reference](docs/STDLIB.md) · [Memory management](specs/MEMORY_ALLOCATION.md) · [Specifications](specs) · [Guides](docs/README.md)

Corbo is an experimental systems language. A function can take a value, change it and give it back automatically.

[**How Corbo works**](specs/RULES.md) explains the seven ownership rules, how to read a function signature and where values live in memory. Start there for the model or try the example below.

## One value, two names, one active owner

Will `result` be 40 or 42? `:=` gives `current` temporary ownership of `count`. The two names take turns controlling the same value.

<!-- corbo first exit=0 -->
```rust
fn main() {
    let count = 40;

    {
        let current := count;
        current += 2;
    }

    let result = count;
}
```

**42.** At the inner block’s closing brace, `current` gives the value back. Corbo calls this **restitution**. The update survives the block.

### What if you remove the braces?

**Rejected · E0402** — `current` still owns the value when the last line reads `count`. Restore the inner block to end the acquisition before that read.

<!-- corbo mask error=E0402 -->
```rust
fn main() {
    let count = 40;
    let current := count;
    current += 2;
    let result = count;
}
```

This is Corbo’s **Zero Ref** model. Checked code works with values. The compiler tracks who can use each value and when an acquisition ends. Direct address manipulation belongs inside `unchecked`.

## Corbo by example

[Install](#installation) · [Run a snippet](#build-and-run) · [Specifications](#read-the-specifications)

- [Language basics](#language-basics) — Loops, tuples, constructors and pattern matching
- [Absence and errors](#absence-and-errors) — `Option`, `Result` and early returns
- [Ownership and calls](#ownership-and-calls) — Scalar copies, `read`, `retain`, `from` and `scope`
- [Arrays and partial acquisitions](#arrays-and-partial-acquisitions) — Fixed sizes, indexing and `leaves`
- [Generic code](#generic-code) — Type lists and method contracts
- [Memory and collections](#memory-and-collections) — Layout, regions, vectors, pools, maps, UTF-8 and iterators
- [Async and threads](#async-and-threads) — Partial fields, Babi, timers, locks and channels
- [Files and native code](#files-and-native-code) — File cleanup, `unchecked` and C++

Every program stands alone. Examples marked **Rejected** show a compiler rule you can test with `corboc check`. GitHub uses Rust highlighting for the Corbo snippets.

## Installation

This repository builds [corboc](compiler/README.md) and its language server.
It includes the [standard library](stdlib/src), [native runtime](stdlib/native/runtime),
[editor plugins](ide/README.md) and [language specifications](specs/README.md).

Use stable Rust with Cargo and a C++17 toolchain. On macOS, install the
Xcode Command Line Tools. The [compiler guide](compiler/README.md#how-to-install)
covers Linux dependencies, std discovery and CMake packages. A C++ host can
[call exported Corbo functions and methods](docs/stages/134-extern.md).

```sh
git clone https://github.com/omework/corbo-lang.git
cd corbo-lang
cargo install --locked --path .
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export CORBO_STDLIB_DIR="$PWD/stdlib/src"
corboc --version
```

For Corbo highlighting and language server support, install the [IntelliJ IDEA and RustRover plugin](ide/intellij/README.md) or the [VS Code extension](ide/vscode/README.md).

## Build and run

Save the first program as `main.crb`. Run these commands in the same shell you used for installation. The first example uses `fn main() {}`. It finishes silently with exit status `0`, which the last command displays. The value `42` stays in the local variable `result`.

Some examples use `fn main() i64` to make a calculation visible through `echo $?`. Declare the return type explicitly when returning a value. Command-line tools conventionally return `0` for success and a nonzero status for failure.

```sh
corboc check main.crb
corboc build main.crb -o demo
./demo
echo $?
```

<details>
<summary>Build the Batch package from this checkout</summary>

To build the [batch package](examples/ownership/batch/src/main.crb) with the compiler
in your working tree, run these commands from the repository root.

```sh
cargo build --release --locked
compiler=target/release/corboc
mkdir -p build
"$compiler" check examples/ownership/batch --stdlib-dir stdlib/src
"$compiler" build examples/ownership/batch --stdlib-dir stdlib/src -o build/batch
./build/batch
echo $?
```

The explicit `--stdlib-dir` makes the compiler consume
the sources you are editing here. For a single file, try the [Vector client](stdlib/tests/vector.crb).

```sh
"$compiler" check stdlib/tests/vector.crb --stdlib-dir stdlib/src
"$compiler" check examples/ownership/batch --stdlib-dir stdlib/src --watch
```

</details>

## Language basics

### Return two values

`read` allows inspection of the input. The return type describes a pair. Destructuring gives each component its own name.

<!-- corbo tuple exit=0 -->
```rust
fn split_minutes(total: read i64) (i64, i64) {
    return (total / 60, total % 60);
}

fn main() {
    let (hours, minutes) = split_minutes(125);
    let total = hours * 60 + minutes;
}
```

The input of `125` minutes becomes `(2, 5)`. The caller converts it back to **125** minutes.

### Skip an iteration or stop the loop

`0..10` excludes 10. `continue` skips the even numbers and `break` stops at 7. The sum is **9**.

<!-- corbo flow exit=0 -->
```rust
fn main() {
    let sum = 0;

    for n in 0..10 {
        if n == 7 {
            break;
        }
        if n % 2 == 0 {
            continue;
        }
        sum += n;
    }
}
```

### Construct a read-only point

Both constructors initialize every field. The arguments select the overload. Once construction finishes, `: read` protects the entire point. The difference between the two sums is **42**.

<!-- corbo new exit=42 -->
```rust
struct Point: read {
    x: i64;
    y: i64;

    new() {
        self.x = 0;
        self.y = 0;
    }

    new(x: read i64, y: read i64) {
        self.x = x;
        self.y = y;
    }

    fn sum(self: read) i64 {
        return self.x + self.y;
    }
}

fn main() i64 {
    let origin = Point::new();
    let point = Point::new(12, 30);
    return point.sum() - origin.sum();
}
```

### Leave a field unset

**Rejected · E0414** — Even a mutable `Point` must have both coordinates on every successful constructor exit. The diagnostic names `y`. Add `self.y = 0;` to complete initialization.

<!-- corbo missing error=E0414 -->
```rust
struct Point {
    x: i64;
    y: i64;

    new() {
        self.x = 0;
    }
}

fn main() {
    let point = Point::new();
}
```

### Match a command and its payload

Only `Add` carries an amount. `match` makes it available inside that arm. The commands reset `total` and then bring it to **42**.

<!-- corbo enum exit=42 -->
```rust
enum Command {
    Add(i64),
    Reset,
}

fn apply(total: i64, command: retain Command) {
    match command {
        Command::Add(amount) => { total += amount; },
        Command::Reset => { total = 0; }
    }
}

fn main() i64 {
    let total = 99;
    apply(total, Command::Reset);
    apply(total, Command::Add(42));
    return total;
}
```

### Test a variant before acquiring its payload

`is not` checks the tag. The postfix `return` skips the rest of `adjust` for `Reset`. For `Add`, the guard after `;` can read `amount`. Only the body can change it. When the block ends, the command gets its updated payload back.

<!-- corbo guarded-enum exit=42 -->
```rust
enum Command {
    Add(i64),
    Reset,
}

fn adjust(command: Command) {
    return if command is not Command::Add;

    if command is Command::Add(amount); amount > 0 {
        amount += 2;
    }
}

fn main() i64 {
    let command = Command::Add(40);
    adjust(command);

    if command is Command::Add(amount) {
        let result = amount;
        return result;
    }
    return 0;
}
```
## Absence and errors

### Extract an optional value

Import `Option` to name the type. `Some` and `None` are available directly. `if let` enters the block only when there is a value. Try changing `84` to `83` to get **1** instead of **42**.

<!-- corbo option exit=42 -->
```rust
use std::Option;

fn half(n: read i64) Option<i64> {
    if n % 2 == 0 {
        return Some(n / 2);
    }
    return None;
}

fn main() i64 {
    if let value = half(84) {
        return value;
    }
    return 1;
}
```

### Propagate an error and choose where to handle it

`?` passes the declared error back through `score`. At the program boundary, `?.return(1)` turns failure into exit code **1**. `score(2)` succeeds with **42**. Try `score(0)` to take the error path.

<!-- corbo result exit=42 -->
```rust
use std::Result;

enum InputError {
    Empty,
}

fn average(sum: read i64, count: read i64) Result<i64, InputError> {
    if count == 0 {
        return Err(InputError::Empty);
    }
    return Ok(sum / count);
}

fn score(count: read i64) Result<i64, InputError> {
    let mean = average(80, count)?;
    return Ok(mean + 2);
}

fn main() i64 {
    let points = score(2)?.return(1);
    return points;
}
```

## Ownership and calls

### Copy a scalar, then pass it to a function

`let copy = original` copies the integer. Each ordinary call temporarily acquires `copy` and gives it back after the increment. The final addition is `20 + 22`.

<!-- corbo copy exit=0 -->
```rust
fn increment(n: i64) {
    n += 1;
}

fn main() {
    let original = 20;
    let copy = original;

    increment(copy);
    increment(copy);
    let sum = original + copy;
}
```

### Promise read-only access

**Rejected · E0501** — Adding `read` to the parameter makes the write illegal inside `increment`. Remove `read` if changing the caller’s value is the purpose of the function.

<!-- corbo readonly error=E0501 -->
```rust
fn increment(n: read i64) {
    n += 1;
}

fn main() {
    let count = 40;
    increment(count);
}
```

### Hand a ticket over permanently

`let pass = ticket` transfers the whole ticket. `redeem` takes it permanently with `retain`. The seat number is a scalar, so `number` is an independent copy. The program returns **42**.

<!-- corbo move exit=42 -->
```rust
struct Ticket {
    seat: i64;

    new(seat: read i64) {
        self.seat = seat;
    }
}

fn redeem(ticket: retain Ticket) i64 {
    let number = ticket.seat;
    return number;
}

fn main() i64 {
    let ticket = Ticket::new(42);
    let pass = ticket;
    return redeem(pass);
}
```

### Redeem the same ticket twice

**Rejected · E0401** — `retain` means **no restitution**. Ending the first call cannot make the ticket available for a second use.

<!-- corbo moved error=E0401 -->
```rust
struct Ticket {
    new() {}
}

fn redeem(ticket: retain Ticket) {}

fn main() {
    let ticket = Ticket::new();
    redeem(ticket);
    redeem(ticket);
}
```

### Say where a result can come from

`from a | b` permits either input as the source. While `winner` lives, the caller must leave both candidates alone. The body picks `right`, which becomes `22`. After restitution, the sum is **42**.

<!-- corbo from exit=42 -->
```rust
fn larger(a: i64, b: i64) i64
from a | b {
    if a > b {
        return a;
    }
    return b;
}

fn main() i64 {
    let left = 20;
    let right = 21;

    {
        let winner := larger(left, right);
        winner += 1;
    }

    return left + right;
}
```

### Keep an acquisition inside a scope

`scope` limits the lifetime of the returned handle. `from value` identifies the input it keeps acquired. `*handle` reaches that value. When the block ends, `count` is available again and contains **42**.

<!-- corbo handle exit=42 -->
```rust
use std::Handle;

fn wrap(value: i64) scope Handle<i64>
from value {
    return Handle::new(value);
}

fn main() i64 {
    let count = 40;

    {
        let handle = wrap(count);
        let value := *handle;
        value += 2;
    }

    return count;
}
```

## Arrays and partial acquisitions

### Construct every item independently

`[Counter; 3]` has a fixed length. Repetition calls `Counter::new()` three times. Writing the first counter leaves the other two at zero. The sum is **42**.

<!-- corbo array exit=42 -->
```rust
struct Counter {
    n: i64;

    new() {
        self.n = 0;
    }
}

fn main() i64 {
    let counters: [Counter; 3] = [Counter::new(); 3];
    counters[0].n = 42;
    return counters[0].n + counters[1].n + counters[2].n;
}
```

### Keep two different elements active

`pair[i]` calls `index`. The `leaves` clause identifies the part that may become unavailable. The compiler can prove that indices `0` and `1` are disjoint, so both acquisitions can coexist. The sum is **42**.

<!-- corbo leaves exit=42 -->
```rust
struct Pair {
    values: [i64; 2];

    new() {
        self.values = [20, 22];
    }

    fn index(self, i: read usize) i64
    leaves self - .values[i] {
        return self.values[i];
    }
}

fn main() i64 {
    let pair = Pair::new();
    let left := pair[0];
    let right := pair[1];
    return left + right;
}
```

### Acquire the same element twice

**Rejected · E0406** — Both acquisitions select element zero. Change the second index to `1` or end the first acquisition before starting the second.

<!-- corbo conflict error=E0406 -->
```rust
fn main() i64 {
    let values: [i64; 2] = [20, 22];
    let first := values[0];
    let again := values[0];
    return first + again;
}
```

## Generic code

### Limit a type parameter with `is`

`is` lists the accepted types. Here the caller explicitly selects `i64` and gets **42**.

<!-- corbo generic exit=0 -->
```rust
#(type: T is i32 | i64)
fn twice(value: read T) T {
    return value + value;
}

fn main() {
    let answer = twice<i64>(21);
}
```

### Describe a required method

`with` specifies which methods a type must provide. Here `same` requires `eq` with read-only operands. The [standard library](stdlib/src/primitives/scalars.crb) provides it for integers, so `same(21, 21)` gives `true`.

<!-- corbo constraint exit=0 -->
```rust
#(type: T with {
    fn eq(self: read, other: read Self) bool;
})
fn same(a: read T, b: read T) bool {
    return a.eq(b);
}

fn main() {
    let equal = same(21, 21);
}
```

## Memory and collections

### Inspect the storage layout

The compiler computes the size (`SIZE`) and required alignment (`ALIGN`) in bytes. Here a pixel takes three bytes and can start at any byte boundary. Both checks pass, giving exit code **0**.

<!-- corbo layout exit=0 -->
```rust
struct Pixel {
    red: u8;
    green: u8;
    blue: u8;
}

fn main() i64 {
    let bytes: usize = Pixel::SIZE * 10;
    if bytes == 30 && Pixel::ALIGN == 1 {
        return 0;
    }
    return 1;
}
```

### When does a program need a region budget?

Corbo uses the **datastack** automatically. For a fixed array such as `[i64; 3]`, the compiler already knows how many bytes to reserve. No annotation is needed.

A `Vector<i64>` starts empty and can grow. Its descriptor has a fixed size, but how many elements should it have room for? The programmer sets that budget at compile time.

- `#(datastack: region_size = 1K)` sets a default of **1,024 bytes per growing region**. Two vectors each get their own budget. This setting does not set the size of the whole datastack.
- `#(stack_region: max_size = 1K)` sets a budget locally for creations inside a block. It takes precedence over the default. The [point example](#construct-a-point-in-a-vector) uses it on its own.

Each snippet is a separate program, so each one that creates growing storage needs a budget. Within a program, one default can cover many collections. Without an applicable budget, the compiler reports `E0604`.

Read about [memory management](specs/MEMORY_ALLOCATION.md), [region configuration](specs/MEMORY_ALLOCATION.md#442-configuration) and [when reserved pages use physical memory](specs/MEMORY_ALLOCATION.md#411-virtual-reservation-and-on-demand-page-commitment).

### Bound a vector

The [vector example](examples/collections/budget/main.crb) reserves a 1 KiB region
for the elements. With 8 bytes per `i64`, there is room for **128 integers**. The vector starts empty. Each `push` initializes one more
integer in that region.

<!-- corbo vector exit=36 -->
```rust
use std::Vector;

#(datastack: region_size = 1K)
fn main() i64 {
    let numbers = Vector<i64>::new();
    let next: i64 = 10;

    while next <= 14 {
        numbers.push(next);
        next += 2;
    }

    return numbers[0] + numbers[1] + numbers[2];
}
```

Exceeding the region’s capacity stops the program.
The three values are `10`, `12` and `14`. The program returns their sum, **36**.

### Construct a point in a vector

`Vector` declares `alias push = new`. The arguments to `push` select the constructor of `Point`. The point is built directly in its slot. Its coordinates add up to **42**.

<!-- corbo storage exit=42 -->
```rust
use std::Vector;

struct Point {
    x: i64;
    y: i64;

    new(x: read i64, y: read i64) {
        self.x = x;
        self.y = y;
    }
}

fn main() i64 {
    #(stack_region: max_size = 1K)
    {
        let points = Vector<Point>::new();
        points.push(17, 25);
        let point := points[0];
        return point.x + point.y;
    }
}
```

### Return a pool slot for reuse

Ending `item` releases the acquisition of slot zero. The pool keeps the counter and its updated value. Acquiring the same slot again gives **42**.

<!-- corbo pool exit=42 -->
```rust
use std::collections::Pool;

#(datastack: region_size = 4K)
struct Counter {
    n: i64;

    new(n: read i64) {
        self.n = n;
    }

    pub fn bump(self) {
        self.n += 1;
    }

    pub fn value(self: read) i64 {
        let result = self.n;
        return result;
    }
}

fn main() i64 {
    let pool = Pool<Counter>::new();
    pool.insert(40);

    {
        let item = pool.get(0);
        item.bump();
        item.bump();
    }

    let again = pool.get(0);
    return again.value();
}
```

### Replace a value by key

`HashMap` uses the key’s `hash` and `eq` methods. Inserting `"red"` again updates its entry. `get` returns an `Option` containing **42**.

<!-- corbo map exit=42 -->
```rust
use std::collections::HashMap;
use std::Option;

#(datastack: region_size = 4K)
fn main() i64 {
    let scores = HashMap<str, i64>::new();
    scores.insert("red", 20);
    scores.insert("red", 42);

    match scores.get("red") {
        Option::Some(n) => {
            let score = n;
            return score;
        },
        Option::None => { return 1; }
    }
}
```

### Slice text

In the [text example](examples/basics/range/main.crb), `é` occupies two UTF-8
bytes. The range starts at byte 3 and stops just before byte 5.

<!-- corbo slice exit=0 -->
```rust
use std::String;

#(datastack: region_size = 1K)
fn main() i64 {
    let text = String::new();
    text.push_str("café");

    {
        let accent := text[3..5];
        if accent.len() != 2 {
            return 1;
        }
    }

    text.push_str("!");
    if text.len() != 6 {
        return 2;
    }

    return 0;
}
```

`accent` uses the bytes in `text` without copying them. Splitting `é` with
`text[3..4]` would stop the program. The inner block ends
the acquisition, so `text` can grow again. Appending `!` brings the length
to six bytes. The program returns **0** when both length checks pass.

### Transform items on demand

`next` supplies one item at a time. `map` converts minutes to seconds only when the caller asks for a value. The first request returns **180**.

<!-- corbo iter exit=180 -->
```rust
use std::{Handle, Option};
use std::iter::iter;

struct Countdown {
    n: i64;

    new() {
        self.n = 3;
    }

    pub fn next(self) Option<i64> {
        if self.n == 0 {
            return None;
        }
        let value = self.n;
        self.n -= 1;
        return Some(value);
    }
}

fn main() i64 {
    let source = Countdown::new();
    let items = iter<i64, Countdown>(Handle::new(source));
    let seconds = items.map(|n: i64| { n * 60 });
    let first = seconds.next()?.return(1);
    return first;
}
```

## Async and threads

### A field at a time

A batch has a vector and a number to add to its first element. While a Future
holds the vector, the caller can still change the number.

<!-- corbo batch exit=42 -->
```rust
use std::Vector;
use std::babi;

#(datastack: region_size = 1K)
struct Batch {
    values: Vector<i64>;
    bias: i64;

    new() {
        self.values = Vector<i64>::new();
        self.bias = 0;
    }
}

async fn fill(batch: Batch{values}) {
    yield;
    batch.values.push(40);
}

async fn process() i64 {
    let batch = Batch::new();
    let pending = fill(batch);

    batch.bias = 2;
    pending.await;

    return batch.values[0] + batch.bias;
}

fn main() i64 {
    let task = babi::spawn(process());
    return task.join();
}
```

Babi runs `process()`, which owns the batch. Creating `pending` gives
`fill` only `batch.values`, so `process` can still update `bias`.
Inside `process`, `pending.await` completes the operation and restores the
vector. In `main`, `task.join()` collects the result from Babi's task handle.
The program returns **42**.

Try reading the vector before `pending.await`. The compiler rejects the
overlap. The [negative client](stdlib/tests/negative/partial_masked.crb)
exercises the same check with a second write.

### Schedule two tasks

The [Babi example](examples/async/workers/main.crb) schedules both tasks
before waiting for either result. Each task yields once and returns `21`.

<!-- corbo workers exit=42 -->
```rust
use std::babi;

async fn answer() i64 {
    yield;
    return 21;
}

fn main() i64 {
    let left = babi::spawn(answer());
    let right = babi::spawn(answer());

    return left.join() + right.join();
}
```

Each `join()` collects one result. The program returns **42**.

### Wait for a timer in an async block

Babi accepts an anonymous async block. Inside it, `.await` consumes the Future returned by `sleep`. The following `?.return(1)` handles a timer failure. Success gives **42**.

<!-- corbo block exit=42 -->
```rust
use std::babi;
use std::time::Duration;
use std::time::asyn::sleep;

fn main() i64 {
    let task = babi::spawn({
        let delay = Duration::from_millis(2);
        sleep(delay).await?.return(1);
        return 42;
    });

    return task.join();
}
```

### Release a lock at the end of a block

`MutexState` protects an existing `send` value, including a struct without a `clone` method. `counter.clone()` shares its lock. Leaving the guard’s block releases the lock, so the second acquisition reads **42**. Use `std::sync` for blocking access and `std::sync::asyn` for asynchronous access.

<!-- corbo mutex exit=42 -->
```rust
use std::sync::asyn::MutexState;
use std::babi;

async fn update() i64 {
    let value = 40;
    let state = MutexState<i64>::new(value);
    let counter = state.mutex();

    {
        let guard = counter.lock().await;
        let number := guard.deref();
        number += 2;
    }

    let guard = counter.lock().await;
    return guard.deref() + 0;
}

fn main() i64 {
    let job = babi::spawn(update());
    return job.join();
}
```

A struct can own both the protected value and its mutex state. See how [Table protects its dispatcher](specs/STORAGE.md#protecting-a-sibling-field) while keeping other fields accessible.

### Run a closure on a dedicated thread

`thread::spawn` takes a synchronous closure. Its captured data must be transferable between threads. `join()` waits for the thread and returns **42**.

<!-- corbo thread exit=42 -->
```rust
use std::thread;

fn main() i64 {
    let base = 40;
    let worker = thread::spawn(|| {
        return base + 2;
    });

    return worker.join();
}
```

### Keep a type on its own thread

**Rejected · E0309** — Types are `send` by default. `Local` opts out with `!send`. The contract alone rules out this call, even though `dispatch` has an empty body.

<!-- corbo local error=E0309 -->
```rust
struct Local: !send {
    new() {}
}

#(type: T)
fn dispatch(item: retain send T) {}

fn main() {
    dispatch(Local::new());
}
```

### Drain a bounded channel

The channel holds two items. Closing the sender still lets the receiver read both queued values. Their sum is **42**.

<!-- corbo chan exit=42 -->
```rust
use std::sync::channel::Channel;

fn main() i64 {
    let sender = Channel<i64>::open(2)?.return(1);
    let receiver = sender.endpoint();

    sender.send(40)?.return(2);
    sender.send(2)?.return(3);
    sender.close();

    let a = receiver.recv()?.return(4);
    let b = receiver.recv()?.return(5);
    return a + b;
}
```

[Channel::open](stdlib/src/sync/channel/channel.crb) is a public static method.
It returns a `Result` because a capacity of zero produces `ChannelError::InvalidCapacity`.
On success, it calls the private `new` constructor with the native channel handle.

## Files and native code

### Close a file before deleting it

Run this in a writable directory. `CREATE_NEW` fails if `corbo-demo.tmp` already exists. The inner block closes the newly created file before deletion. Success returns **0**.

<!-- corbo file exit=0 -->
```rust
use std::io::{File, FileMode, FilePerm};

fn main() i64 {
    {
        let mode = FileMode::READ_WRITE | FileMode::CREATE_NEW;
        let file = File::create("corbo-demo.tmp", mode, FilePerm::DefaultMode)?.return(1);
        let info = file.stats()?.return(2);
        if info.size() != 0 {
            return 3;
        }
    }

    File::delete("corbo-demo.tmp")?.return(4);
    return 0;
}
```

### Use a native address inside `unchecked`

`addrof` exposes the address of `count` inside `unchecked`. The C++ block updates that integer in place to **42**. The programmer must use the correct type, stay in bounds and keep the address within its valid lifetime.

<!-- corbo native exit=42 -->
```rust
fn main() i64 {
    let count: i64 = 40;

    unchecked {
        let p = addrof(count);
        @c++(includes={"stdint.h"}) {
            *static_cast<int64_t*>(${p}) += 2;
        }
    }

    return count;
}
```

C++ can also [append to a live Corbo vector or create a local vector](docs/stages/131-native-scopes.md#vectors).
See the [round trip](tests/support/native_vector.crb) for an example that reads the updated items back in Corbo.

### Watch cleanup happen

`clean` runs when each report is destroyed. The inner block ends first, so this program prints `2` and then `1` on separate lines.

<!-- corbo clean exit=0 stdout=2\n1\n -->
```rust
struct Report {
    code: i64;

    new(code: read i64) {
        self.code = code;
    }

    fn clean(self) {
        let code = self.code;
        unchecked {
            @c++(includes={"stdio.h"}) {
                printf("%lld\n", static_cast<long long>(${code}));
            }
        }
    }
}

fn main() {
    let outer = Report::new(1);
    {
        let inner = Report::new(2);
    }
}
```

## Read the specifications

Start with [How Corbo works](specs/RULES.md). For details, read the [seven core rules](specs/RULES_REVISION.md),
[partial acquisitions](specs/PARTIAL_RESOURCES.md) and
[callable contracts](specs/RETURN_CONTRACTS.md). Compare the
[grammar](compiler/src/corbo.ebnf) with the [compiler stages](docs/stages/README.md).
The [compiler checklist](compiler/README.md#compiler-pipeline-checklist)
tracks implementation progress.

## What to explore

| Question | Guide | Running example |
| --- | --- | --- |
| Where does a growing collection store its data? | [Regions and construction](docs/guides/COLLECTIONS_API.md) | [Vector cleanup](stdlib/tests/vector_cleanup.crb) |
| Can a substring share the original bytes? | [String ranges](docs/guides/UTF8_STRINGS.md) | [Nested bounds](stdlib/tests/string_range.crb) |
| How can a stream be used again after buffering? | [Scoped handles and files](docs/guides/FILE.md) | [Buffered file](stdlib/tests/buffered_file.crb) |
| How can a read and a write be pending together? | [Networking](docs/guides/NETWORKING.md) | [TCP split](stdlib/tests/tcp_split.crb) |
| How do I schedule a Future or run a dedicated thread? | [Babi and threads](docs/guides/ASYNC_API.md) | [Babi](stdlib/tests/babi.crb) |
| How do I return a recoverable failure? | [Results and propagation](docs/guides/RESULTS.md) | [Timer](stdlib/tests/async_timer.crb) |

## Working on std

From the repository root, verify that both tours contain the same programs, run the valid ones and check the expected diagnostics. Then run the focused std clients and check the generated reference.

```sh
cargo build --release --locked
python3 scripts/check_readme.py --compiler target/release/corboc
python3 stdlib/tests/run.py --compiler target/release/corboc vector partial string_range babi
python3 scripts/stdlib_docs.py --check
```

See [contributing](CONTRIBUTING.md) for compiler, library and editor tests.
The [verification matrix](docs/VERIFICATION_MATRIX.md) records platform
coverage and open failures. The previous tree is available under the
[pre-consolidation tag](https://github.com/omework/corbo-lang/tree/pre-consolidation).

## Licensing

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). The library carries
[third-party notices](stdlib/THIRD_PARTY_NOTICES.txt).
