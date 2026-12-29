//! One source of stable identifiers, stages and explanations for every client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompilationStage {
    Package,
    Syntax,
    Resolution,
    Types,
    Ownership,
    Permission,
    Memory,
    Constants,
    Backend,
    Native,
}
impl CompilationStage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Syntax => "syntax",
            Self::Resolution => "resolution",
            Self::Types => "type analysis",
            Self::Ownership => "ownership",
            Self::Permission => "permission",
            Self::Memory => "memory planning",
            Self::Constants => "constant evaluation",
            Self::Backend => "backend",
            Self::Native => "native build",
        }
    }
}
macro_rules! catalog {
    ($($id:ident $stage:ident $text:literal;)*)=>{
        #[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
        pub enum DiagnosticCode {$($id,)*}
        impl DiagnosticCode {
            pub fn id(self)-> &'static str { match self { $(Self::$id=>stringify!($id),)* } }
            pub fn stage(self)->CompilationStage {match self { $(Self::$id=>CompilationStage::$stage,)* }}
            pub fn explanation(self)-> &'static str {match self { $(Self::$id=>$text,)* }}
            pub fn parse(name:&str)->Option<Self>{ match name {$ (stringify!($id)=>Some(Self::$id),)* _=>None }}
        }
    };
}
catalog! {
E0001 Package "Corbo could not load an input or package. Check the reported path, package.toml, dependency pins and standard library location.";
E0002 Package "The command or its configuration is invalid. Run `corboc --help` to list supported commands and options.";
E0101 Syntax "A statement needs a terminator. For example, write `let n = 42;` before the next instruction.";
E0102 Syntax "The parser could not continue. Check the highlighted token and the preceding expression for missing punctuation or an unmatched delimiter.";
E0103 Syntax "More than one complete reading of this source is possible. Separate the expressions or use explicit parentheses.";
E0104 Syntax "The native block is malformed. Check its delimiter, language tag and embedded operands.";
E0105 Syntax "The syntax tree could not be constructed. Check the highlighted construct and its surrounding declaration.";
E0201 Resolution "No declaration is visible under this spelling. Check the name, its scope and any required import. For example, use `value` after `let value = 42;`.";
E0202 Resolution "A name was declared more than once in the same scope. Rename one declaration and its uses.";
E0203 Resolution "An import could not be resolved. Check that the package is a direct dependency, the module exists and its declarations are visible.";
E0204 Resolution "This declaration is inaccessible here. Check module visibility and the order in which declarations are introduced.";
E0205 Resolution "This name cannot be used in the indicated position. Check its declaration and the kind of symbol required here.";
E0301 Types "An expression must have the expected type. For example, `let count: i64 = true;` requires either an integer initializer or a bool annotation.";
E0302 Types "The type or its arguments do not meet the declaration's requirements. Check generic arity, allowed types and method contracts.";
E0303 Types "The selected member does not exist on the receiver type. Check its spelling and any required generic constraints.";
E0304 Types "The member is private to its defining module. Use a public method or expose the member explicitly.";
E0305 Types "The arguments must match the callable signature. Check argument count, types and explicit type arguments.";
E0306 Types "The operator requires compatible operands. Check both operand types and the expected result type.";
E0307 Types "The literal must fit the declared numeric type. Use a representable value or choose a wider type.";
E0308 Types "The compiler cannot determine a concrete type. Specify the missing type or type arguments explicitly.";
E0309 Types "A send contract applies to the complete stored value, including fields, payloads, captures and live suspension state.";
E0310 Types "A required feature is missing or incompatible. Compare the receiver, parameter contracts, parameter types and return type with the requirement.";
E0401 Ownership "The previous owner no longer has the value. After `consume(item)` with a retain parameter, using `item` again is invalid. Use it before the transfer, or explicitly clone it before transfer if the type supports cloning.";
E0402 Ownership "A live acquisition can hide a value or one of its components. Put the temporary owner in a smaller block and use the original after restitution.";
E0403 Ownership "Keep the value in the block that first receives it. A scoped method result must end before its receiver. A direct scoped return can forward a fresh result, but cannot extend a local binding.";
E0404 Ownership "A definitive acquisition cannot discard an outstanding restitution obligation. Return the temporary value to its owner before transferring it permanently.";
E0405 Ownership "A temporary acquisition requires a valid restitution destination. An independent fresh result has no previous owner to restore.";
E0406 Ownership "The selected regions may overlap. Use provably disjoint regions or finish the first acquisition before starting the next.";
E0407 Ownership "The declared return relationship must cover the input storage carried by a result. Forwarding x requires `from x`. With `inherits x`, each successful return must carry the constraints of x on a distinct result.";
E0408 Ownership "The target of restitution must still exist when the acquisition ends. A local target cannot survive its declaring scope.";
E0409 Ownership "Struct fields must be definitively owned by the containing structure (CORE-07). An external restitution obligation cannot be stored there.";
E0410 Ownership "An index must select an initialized element. A range must stay within the current bounds. Its end is exclusive and capacity alone does not establish length.";
E0411 Ownership "An acquired address must designate its original value throughout the acquisition. Check the source of the address and the declared return relationship.";
E0412 Ownership "This operation requires an initialized value or a suitable empty destination. Check the previous initialization and the assignment operator.";
E0413 Ownership "The compiler could not establish the required ownership relationship. Check acquisition, construction and scope exits at this location.";
E0414 Ownership "Every successful constructor exit must initialize all fields. Assign each missing field through `self` before returning or reaching the end of `new`, including on conditional paths.";
E0415 Ownership "A constructor may read a field only after initializing it on every path reaching that read. Move its initialization before the first use.";
E0416 Ownership "The compiler cannot supply arguments for a required method. Call it explicitly on every path that destroys the receiver.";
E0417 Ownership "Method properties follow a colon. Use drops to consume self. Only synchronous std or built-in methods may be required, at most one per type.";
E0418 Ownership "The condition cannot be true on this path. Check earlier conditions and writes to the values used in the guarantee.";
E0501 Permission "A read contract or read-only type prevents this write. Mutate the value before read-only acquisition or use an independently owned mutable value.";
E0502 Permission "An address binding cannot be reassigned. Keep the original binding throughout its acquisition.";
E0503 Permission "Native operations and address access require an explicit unchecked block. Verify the safety of the operation before using one.";
E0601 Memory "Every stored type must have a finite compile-time layout. A recursive field cannot contain another complete instance of its own type.";
E0602 Memory "Repeated construction could let distinct live values occupy the same storage. End the earlier value's lifetime or supply separately reserved storage.";
E0603 Memory "No stable location covers the value's required lifetime. Check what escapes and where it is constructed.";
E0604 Memory "The layout or region configuration is invalid. Check alignment, capacity and the configured datastack limits.";
E0701 Constants "This expression cannot be evaluated at compile time. Use constant operands and supported operations.";
E0702 Constants "The result is outside the representable range of its type. Check intermediate values as well as the final result.";
E0703 Constants "A constant depends on itself, directly or indirectly. Break the dependency cycle with an independent value.";
E0704 Constants "A constant operation has invalid operands. Check divisors and shift counts.";
E0705 Constants "This guarantee evaluates to false at compile time. Correct the condition or the constants it uses.";
E0801 Backend "An executable requires a supported main function. A minimal entry point is `fn main() {}`.";
E0802 Backend "The backend cannot emit this construct. Inspect the reported operation and target. No executable has been generated by this build.";
E0901 Native "Native compilation or linking failed. Check the C++17 toolchain, target, external libraries and the tool's diagnostic below.";
}
