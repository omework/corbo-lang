# Corbo specifications

**Start with [How Corbo works](RULES.md).** It brings the seven ownership rules,
memory management, markers and callable contracts together. Follow the examples
from acquisition to cleanup before consulting an individual amendment. The
older documents at the end of this page use different rule numbers.

The [grammar](../compiler/src/corbo.ebnf) defines the syntax accepted by the
compiler. The [stage guides](../docs/stages/README.md) and
[compiler checklist](../compiler/README.md#compiler-pipeline-checklist)
record what is implemented. An approved design can precede its implementation.

## Detailed rules and amendments

1. Start with the [revised rules](RULES_REVISION.md) and
   [implications](RULES_REVISION_IMPLICATIONS.md). The
   [assignment amendment](ASSIGNMENT_OPERATORS_REVISION.md) supersedes
   earlier examples of definitive and temporary acquisition.
2. Follow the [ownership validation process](OWNERSHIP_VALIDATION_PROCESS.md)
   and [return contracts](RETURN_CONTRACTS.md). For applications, see
   [constructors](CONSTRUCTOR.md), [partial resources](PARTIAL_RESOURCES.md)
   and [scoped handles](HANDLE.md).
3. Read [storage](STORAGE.md), [memory planning](MEMORY_ALLOCATION.md),
   [asynchronous execution](ASYNC_RUNTIME.md) and
   [backend optimizations](BACKEND_OPTIMIZATIONS.md).
4. Consult [external dependencies](EXTERNAL_DEPENDENCIES.md) and the
   [CMake guide](../docs/stages/123-cmake-dependencies.md) for native packages.
5. Read [Corbo and C++ interoperability](CPP_INTEROP.md) for runtime
   attachment, direct native std operations and calls into Corbo. The
   [address record analysis](CPP_INTEROP.md#address-records-and-their-cost)
   explains the current ABI. The [compact alternatives](CPP_INTEROP.md#choosing-the-smallest-sufficient-representation)
   are proposals pending review.

## Earlier models and proposals

[Original rules](RULES_ORIGINAL.md), [their implications](RULES_IMPLICATIONS.md),
[ownership](OWNERSHIP.md) and [ownership validation](OWNERSHIP_VALIDATION.md)
provide historical context. Where they disagree, follow the amendments above.
[Mow](MOW.md), [call-site retain](RETAIN.md) and [error handling](ERROR_HANDLING.md)
include design work beyond the current compiler. Check the status of each
proposal before relying on its examples. Current callable parameters still
declare `retain` after the colon.
