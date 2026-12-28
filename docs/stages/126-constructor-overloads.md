# 126 — Constructor overloads and storage aliases

[Construction rules](../../specs/CONSTRUCTOR.md#111-repeated-new-declarations) ·
[Storage provider rules](../../specs/STORAGE.md) ·
[Dedicated constructors](40-constructors.md)

## Source contract

```corbo
use std::Vector;

struct Item {
    value: i64;

    new() {
        self.value = 20;
    }

    new(n: i64) {
        self.value = n;
    }

    new(flag: bool) {
        if flag {
            self.value = 2;
        } else {
            self.value = 0;
        }
    }
}

#(datastack:region_size=1K)
fn main() i64 {
    let items = Vector<Item>::new();
    items.push();
    items.push(20);
    items.push(true);
    return items.index(0).value + items.index(1).value + items.index(2).value;
}
```

The example constructs three items in the vector's own region and returns 42.
The provider declares `alias push = new;` once. It accepts all accessible item
constructors. `items.new(true)` and `Item::new(true)` select the same declaration
as `items.push(true)`. Their destinations differ. The provider operation returns
unit and publishes one initialized item. An ordinary call produces an Item.

Save the example as `items.crb` and run the following from the repository root.

```sh
cargo build --locked
target/debug/corboc build items.crb --stdlib-dir stdlib/src -o target/items
target/items
echo "$?"  # 42
```

## Declaration and selection

1. The existing repeated struct-member production parses each `new` as its
   own `constructor_definition`. Each [AST node](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ast/declarations.rs)
   preserves its CST, implicit self, body, parameters, source span and optional
   return relationship. There is no new grammar production.
2. [Symbol registration](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/symbol/mod.rs) keeps the first lexical
   binding and assigns every constructor a distinct symbol, declaration and
   callable scope. Only overloaded member scopes have a constructor group.
   Non-constructor names keep ordinary duplicate checks. The group is local
   to one struct. The lexical binding alone cannot determine a call target.
3. [Declaration typing](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/type_resolver.rs) rejects duplicate ordered
   lists of parameter types before publishing the signatures. Partial parameters
   use their input base type. Parameter names, visibility, field selections,
   read/retain/send and result relationships cannot distinguish overloads.
   The duplicate diagnostic also points to the original declaration.
4. [Callable resolution](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/callable_resolver.rs) saves the interfaces
   of a direct overloaded path without binding its expression to the first
   declaration. [Provider selection](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/storage.rs) starts with
   the specialized element type. A dependent path such as `T::new(x)` uses
   the concrete owner from its body context.
5. The [common selector](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/overloads.rs) checks arity and
   unifies actual argument slots against each candidate in a private inference
   graph. Only argument subgraphs are imported. A shared import map preserves
   equality between arguments. Generic formals get fresh slots per candidate.
   A failed trial cannot constrain the next candidate. The selected declaration
   must be accessible from the calling module.
6. [Call inference](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/execution.rs) revisits unresolved choices
   as nested argument calls acquire types. A numeric equality class carries
   its integer or floating-point category even through local bindings. This
   rules out `new(bool)` for `new(1)` without choosing an integer width.
   If both `new(u8)` and `new(i64)` remain viable, inference reports ambiguity
   before numeric defaulting. A typed argument such as `let n: u8 = 1;` selects
   the intended constructor. Dependent arguments wait for concrete body typing.

## Downstream guarantees

The selected declaration, substitution, acquisition contracts and result
relationship enter the ordinary call records. The language server follows
the selected symbol for direct calls. If different specializations select
different declarations at one source location, the navigation index suppresses
the ambiguous target.

[Ownership validation](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/lowering.rs) still checks each
constructor's initialization and applies the selected contract at a call.
[Provider placement](114-storage-providers.md) still checks the offset and
destination, constructs in place and updates the initialized length after
completion. The planner, constant stage, executable IR and C++ emitter consume
the existing concrete operation. There is no runtime overload search.

An overloaded constructor path used without a call has no argument list for
selection and is diagnosed. A single constructor can still be used as a
callable value. Named constructors and same-file nominal extensions are
[deferred](../../specs/CONSTRUCTOR.md#12-deferred-organization-of-constructors-and-methods).

## Regression coverage

- [Visibility and identity](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/resolver/tests/visibility.rs) check a
  private first declaration and a public second declaration across modules.
- [Ownership](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/constructor_tests.rs) checks duplicate
  declarations and enforcement of a selected retained parameter through an alias.
- [Diagnostics](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/diagnostics.rs) cover duplicates, no match,
  ambiguous direct and aliased calls, and incomplete initialization.
- [Native programs](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/support/backend_overloads.rs) cover argument
  count and types, generic owners and callers, nested results, a typed numeric
  argument and vector cleanup exactly once per slot in reverse order.
- [LSP](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/lsp.rs) checks go-to-definition for both declarations.
