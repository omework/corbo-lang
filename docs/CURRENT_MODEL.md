# Reading current Corbo programs

[Documentation](README.md) · [Executable example](../examples/current/src/main.crb)

## Follow the owner

A value has a stable address during its lifetime. The compiler tracks which
identifier currently has access. A temporary acquisition masks the previous
owner of that storage. Ending the acquisition restores that owner. This is
**restitution**. A field acquisition can leave a sibling accessible.

| Form | Effect |
| --- | --- |
| `let dst = src;` | Definitive assignment for objects. Scalar assignment copies the value. |
| `let dst := src;` | Temporary initialization. The source must have a restitution origin. |
| `fn visit(x: T)` | Acquire the argument for the call. A returned acquisition can extend its use. |
| `x: read T` | Access through this input cannot modify it. |
| `x: retain T` | Definitive acquisition. The caller gets no restitution. |
| `x: retain send T` | Require a transferable value and acquire it definitively. |
| `x: Batch{values}` | Acquire only the listed field. A partial input cannot be retained. |
| `#(return: partial self.data in scope(i: unique))` | The result may select part of the input. Concurrent selections must have provably distinct keys. |

Return relationships describe permitted sources. A method returning a component
declares the relationship immediately before the body. An independent result
can also be valid. [Vector.index](../stdlib/src/collections.crb) and
[Connection.split](../stdlib/src/net/tcp/socket.crb) show an indexed source
and a joint return respectively.

## Ownership and physical storage

A struct owns its fields definitively. A scoped [Handle](../stdlib/src/handle.crb)
is itself owned. It limits access to an existing value until the holder ends.
The scope restriction propagates to the containing object. A Handle is `!send`.
A checked program can call through it. Its implementation uses `addrof` and
`valueof` inside `unchecked`.

A `[T]` descriptor has a separate bounded region. Capacity comes from the
region configuration at creation. Its initialized length grows as items are
constructed. A range keeps the same storage identity and narrows the allowed
bounds. A derived range cannot widen them. See [collections](COLLECTIONS_API.md).

## Current design records

The links below pin the compiler edition used for this library.

- [Grammar](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/src/corbo.ebnf) and [ownership rules](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/RULES_REVISION.md)
- [Assignment amendment](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/ASSIGNMENT_OPERATORS_REVISION.md) and [definitive fields](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/92-definitive-fields.md)
- [Return contracts](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/RETURN_CONTRACTS.md) and [partial resources](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/PARTIAL_RESOURCES.md)

The return notation and constant materialization policy remain provisional.
This guide describes using the installed APIs. It introduces no language rules.
