# Retain — Call-site ownership transfer

## Principle

For argument transfers, `retain` belongs exclusively to the call site.
The caller chooses the transfer mode. An unqualified argument requests a
temporary acquisition by default. Only the caller can explicitly relinquish
ownership of the original value.

```corbo
process(value);         // Temporary ownership transfer
process(retain value);  // Definitive ownership transfer
```

A temporary transfer carries a restitution obligation. A definitive transfer relinquishes the caller's ownership without restitution. An existing restitution obligation toward another owner must not be silently erased.

## Read permissions

`read` remains part of the callable signature. It constrains modification of the received value independently of the transfer mode. A read-only possession can be transferred definitively.

## Callable compatibility

The compiler derives each argument's ownership requirements from the callable
body, including the calls it makes. A signature alone cannot establish that
the callable can restitute an argument. If the body requires definitive
ownership, the compiler must reject a temporary transfer. It must never
silently promote that transfer to a definitive one.

For example, suppose `Data` is a struct and `normalize` leaves it with
its current owner. Consider each call independently.

```corbo
fn process(value: Data) {
    value.normalize();
}

process(data);         // The caller gets the normalized value back.
process(retain data);  // process destroys the value at scope exit.
```

Both calls are valid. A caller may choose definitive transfer even when
the body could restitute the argument. If the callee transfers the value
to a surviving owner, that owner takes over responsibility for destruction.

`Vector.push` illustrates a body that requires definitive ownership. These
are two alternative calls with an owned, non-scalar value.

```corbo
vector.push(retain value);
vector.push(retain value.clone());
```

The first call relinquishes `value`. The second relinquishes the independent
value produced by `clone()` and leaves the original available. Storing the
item permanently in the vector prevents restitution to its previous owner.

## Required diagnostic

Suppose `store` receives `value: Data` and permanently transfers it to a
collection. Report the incompatibility at the caller's argument, even if
the caller never uses `data` again.

```text
error: cannot restitute 'data' after calling 'store'

  12 | store(data);
             ^^^^ temporary acquisition

   4 | collection.push(retain value);
                       ^^^^^^^^^^^^ ownership transferred permanently

help: transfer ownership explicitly
  12 | store(retain data);
```

For nested calls, preserve the source location and argument-to-parameter
mapping at each step. Show the chain from the rejected argument through
intermediate calls to the operation that prevents restitution. A change
in a dependency that introduces this requirement must surface at the
affected call site.

Suggest `retain` only when the caller can legally relinquish the value.
If it already owes restitution to another owner, explain that obligation
and point to its origin instead.

## Ownership validation

The existing two-pass, scope-based ownership validation remains the foundation.

1. The first pass analyzes the scope using callable signatures and records callable nodes.
2. The second pass analyzes callable bodies and establishes their ownership implications. These implications are checked against the signature where relevant and against the actual call conditions.

The callable analysis context can contain the signature, call and body. Existing ownership mutations and scope-state rules remain applicable.

Return propagation annotations, such as `#(return: a | b)`, remain part of the callable contract. They describe possible origins of returned ownership, independently of the call-site decision to retain an argument.

## Scope finalization

The compiler checks compatibility statically. At scope exit, the runtime
finalizes each possession according to the actual ownership state of that
invocation.

- Temporary possessions are restituted according to their obligations.
- Definitively owned values are destroyed if their ownership has not been transferred to a value surviving the scope.
- Values whose ownership survives the scope are not destroyed by that scope.

Destruction of a value remains distinct from reclamation of its storage. The existing scope-based memory planning and cursor restoration rules remain unchanged.

## Code generation and optimization

The same callable implementation can support different compatible transfer modes. Its effective destruction behavior depends on the ownership conditions of the invocation; separate generated implementations are not required solely because of `retain`.

Static resolution of destruction decisions is a future optimization wherever the compiler can prove the effective ownership state. It is not a requirement of the language semantics.

## Superseded rule

This revision supersedes the previous rule that `retain` is declared on callable parameters. The decision to relinquish ownership belongs to the caller; the callable's behavior determines whether that decision is admissible.
