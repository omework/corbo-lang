//! Executable value IR, including stored activations, from saved flow/resources.
//! Proof witnesses establish placement/release; they are never an instruction stream.
use crate::{
    ast::{self, NodeId, Span},
    body_typer::BodyKey,
    constant_eval::ConstantInfo,
    memory::{Layout, SiteId},
    ownership::{BlockId, SlotId},
    program::Target,
};
use std::sync::Arc;
mod access;
pub use access::{AccessContract, Acquisition};
mod cleanup_plan;
mod cpp;
mod finalization;
mod lower;
pub(crate) mod operands;
mod ownership_metadata;
#[cfg(test)]
mod tests;
pub use lower::Backend;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendErrorKind {
    ConstantsRequired,
    EntryRequired,
    InvalidEntry,
    Unsupported(String),
    InconsistentEvidence(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendError {
    pub node: NodeId,
    pub span: Span,
    pub body: Option<BodyKey>,
    pub kind: BackendErrorKind,
}
impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: backend: {:?}",
            self.span.line, self.span.column, self.kind
        )
    }
}
impl std::error::Error for BackendError {}

/// Executable value category. Aggregates use component cells, never scalar bit copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Unit,
    Integer {
        signed: bool,
        bits: u32,
    },
    F32,
    F64,
    Bool,
    Char,
    /// A statically resolved direct callee, never a native function pointer value.
    DirectCallable,
    NativeAddress,
    Aggregate,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Unit,
    Resource(usize),
    EvidenceOnly,
    /// Supplied by a checked sequence-cell initialization at its saved CFG point.
    PreparedComponent,
    Result {
        offset: u64,
    },
    Inline {
        container: SiteId,
        offset: u64,
    },
    Attached {
        requirement: usize,
        offset: u64,
    },
    StateFrame {
        offset: u64,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    pub site: SiteId,
    pub layout: Layout,
    pub forbidden_tail: u64,
    pub storage: Storage,
}
/// A saved bounded component path; no names or type resolution at emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceComponent {
    pub index: u64,
    pub stride: u64,
    pub alignment: u64,
    pub raw: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentLayout {
    pub sequence: Option<SequenceComponent>,
    pub ty: crate::types::TypeId,
    pub offset: u64,
    pub inline: bool,
    pub layout: Layout,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub slot: SlotId,
    pub fields: Vec<ComponentLayout>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Discriminant {
    pub offset: u64,
    pub value: u32,
}
/// A saved incoming component's finalization disposition, separate from bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Disposition {
    Definitive(bool),
    /// Index into this function’s saved cleanup inputs, selected at entry.
    Input(usize),
    /// Compile-time dependency on a path-specific, already proved binding.
    Value {
        source: Place,
        guards: Vec<(Place, Discriminant)>,
    },
    All(Vec<Disposition>),
    Selected {
        receipt: Place,
        candidate: Place,
    },
}
impl Place {
    pub fn whole(slot: SlotId) -> Self {
        Self {
            slot,
            fields: vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocationBase {
    ItemRegion {
        slot: SlotId,
        size: CallbackSize,
        tail: u64,
    },
    Prepared(SlotId),
    Resource(usize),
    Input(SlotId),
    Result,
    StateFrame,
    Attached(usize),
    Component(Box<Location>, ComponentLayout),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    Fixed(u64),
    /// The remaining checked span of the supplied bounded capability.
    Bound,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub base: LocationBase,
    pub offset: u64,
    pub extent: Extent,
    pub alignment: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub independent: bool,
    pub id: usize,
    pub layout: Layout,
    pub tail: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScalarInput {
    Place(Place),
    Bits(u64),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rvalue {
    Bits(u64),
    ComputedBinary {
        operator: ast::BinaryOperatorKind,
        operands: [ScalarInput; 2],
        input: [ValueKind; 2],
    },
    Unary {
        operator: ast::UnaryOperatorKind,
        input: ValueKind,
    },
    Binary {
        operator: ast::BinaryOperatorKind,
        left: ValueKind,
        right: ValueKind,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewSource {
    Value(Place),
    Descriptor(Location),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewPart {
    pub destination: Location,
    pub fields: Vec<(ComponentLayout, ViewSource)>,
}
/// Saved allocation environment; caller context precedes a definition's fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocationContext {
    pub block: Option<u64>,
    pub global: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignmentCandidate {
    pub place: Place,
    pub guards: Vec<(Place, Discriminant)>,
}
/// An input and a returned projection can designate the same physical cell.
/// Each alternative has its own tag guards before projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingTest {
    pub result: Vec<AssignmentCandidate>,
    pub sources: Vec<AssignmentCandidate>,
}
/// Native inputs consume saved typed places and access facts, not source names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeOperand {
    /// This pointer transports an immutable descriptor even when the
    /// resolved target itself is mutable.
    pub const_pointee: bool,
    pub source: Place,
    pub kind: ValueKind,
    pub read_only: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativePart {
    Text(String),
    Operand(usize),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageInitializer {
    Scalar(Place, ValueKind),
    Constructor(SlotId),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instruction {
    StaticDestination {
        prepared: SlotId,
        layout: Layout,
        scalar: Option<(Place, ValueKind)>,
    },
    PublishStatic {
        descriptor: Place,
        prepared: SlotId,
        element: crate::types::TypeId,
        region_capacity: AllocationContext,
    },
    ResolveStatic {
        descriptor: Place,
        prepared: SlotId,
        target: SlotId,
        site: SiteId,
    },
    /// Forward an existing independent identity, leaving the target untouched.
    TransferStaticKey {
        descriptor: Place,
        destination: Place,
    },
    FreeStatic {
        descriptor: Place,
    },
    PublishStorage {
        sequence: Place,
        stride: u64,
        prepared: SlotId,
    },
    StorageDestination {
        sequence: Place,
        offset: Place,
        stride: u64,
        alignment: u64,
        initializer: StorageInitializer,
    },
    SequenceQuery {
        fixed_length: Option<u64>,
        source: Place,
        kind: crate::types::SequenceQueryKind,
        target: SlotId,
        site: SiteId,
        stride: u64,
        alignment: u64,
        region_capacity: AllocationContext,
    },
    SequenceElement {
        /// Inline arrays carry the extent and element type in the executable plan.
        fixed: Option<(u64, crate::types::TypeId)>,
        source: Place,
        index: Place,
        index_kind: ValueKind,
        target: SlotId,
        stride: u64,
        alignment: u64,
        cell: Option<ComponentLayout>,
    },
    AppendSequence {
        sequence: Place,
        item: Place,
        stored: SlotId,
        stride: u64,
        alignment: u64,
        cell: Option<ComponentLayout>,
        copy: Option<ValueKind>,
    },
    ValueOf {
        binding: Place,
        output: SlotId,
        layout: Layout,
    },
    AddressOf {
        source: Place,
        target: SlotId,
        site: SiteId,
    },
    NativeCpp {
        workspace: AllocationContext,
        includes: Vec<String>,
        parts: Vec<NativePart>,
        operands: Vec<NativeOperand>,
    },
    AssignSelected {
        receipt: Place,
        candidates: Vec<AssignmentCandidate>,
        source: Place,
        alias: bool,
        definitive: Option<bool>,
        site: Option<SiteId>,
        materialize: Option<SiteId>,
        kind: ValueKind,
    },
    CaptureDeferred {
        definition: String,
        callee: usize,
        target: SlotId,
        site: SiteId,
        captures: Vec<(ComponentLayout, Place)>,
        output: Option<Location>,
        attachments: Vec<(usize, Location)>,
        allocation_context: AllocationContext,
        is_send: bool,
    },
    Checkpoint {
        cancel: Vec<Instruction>,
        yielding: bool,
    },
    AwaitDeferred {
        cancel: Vec<Instruction>,
        callee: usize,
        suspend: bool,
        source: Place,
        output: SlotId,
    },
    Finalize {
        /// Concrete destructor selected before publishing the executable IR.
        plan: usize,
        source: Place,
        ty: crate::types::TypeId,
        disposition: Disposition,
        guards: Vec<(Place, Discriminant)>,
        region_capacity: AllocationContext,
    },
    Evidence {
        values: Vec<(Place, Vec<(Place, Discriminant)>, Disposition)>,
    },
    String {
        target: SlotId,
        bytes: Vec<u8>,
        site: Option<SiteId>,
    },
    View {
        target: SlotId,
        root: Location,
        parts: Vec<ViewPart>,
    },
    ByteRange {
        source: Place,
        interval: Option<crate::ownership::ByteRange>,
        endpoints: Option<[(Place, ValueKind); 2]>,
        output: SlotId,
        site: SiteId,
    },
    InitializeBytes {
        target: Place,
        backing: Location,
    },
    Reserve(usize),
    Release(usize),
    /// Retire the other whole candidate roots after the callee has finalized
    /// its locals. Compare the returned reservation token, including stack ID.
    ReleaseUnselected {
        output: SlotId,
        resources: Vec<usize>,
    },
    /// Read before source finalization or a later operand's side effects.
    Snapshot {
        register: NodeId,
        index: usize,
        source: Place,
        kind: ValueKind,
        logical: bool,
    },
    Value {
        target: SlotId,
        site: SiteId,
        kind: ValueKind,
        value: Rvalue,
        register: NodeId,
    },
    Constant {
        target: SlotId,
        bits: u64,
        definitive: bool,
    },
    Alias {
        target: Place,
        source: Place,
        definitive: Option<bool>,
    },
    Vacant(SlotId),
    Cleanup {
        callee: usize,
        source: Place,
        attachments: Vec<(usize, Location)>,
        guards: Vec<(Place, Discriminant)>,
        disposition: Disposition,
        allocation_context: AllocationContext,
    },
    BindStorage {
        target: SlotId,
        site: SiteId,
    },
    Initialize {
        target: Place,
        fields: Vec<ComponentLayout>,
    },
    Compose {
        target: SlotId,
        site: SiteId,
        fields: Vec<(ComponentLayout, Place)>,
        discriminant: Option<Discriminant>,
        callable: Option<usize>,
    },

    Copy {
        target: SlotId,
        source: Place,
        site: SiteId,
        kind: ValueKind,
    },
    Write {
        target: Place,
        source: Place,
        site: Option<SiteId>,
        materialize: Option<SiteId>,
        kind: ValueKind,
    },
    Call {
        callee: usize,
        descriptor: Option<Place>,
        arguments: Vec<Place>,
        output: SlotId,
        result_site: Option<SiteId>,
        /// Supplied storage is distinct from the returned value binding.
        result: Option<Location>,
        attachments: Vec<(usize, Location)>,
        allocation_context: AllocationContext,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminator {
    /// Follow the actual returned binding directly to a compiled successor.
    SelectBinding {
        branches: Vec<(Vec<BindingTest>, BlockId)>,
        fallback: BlockId,
    },
    /// Continue at the successor of a synchronous return or completed await.
    Resume(Vec<BlockId>),
    StringEqual {
        source: Place,
        bytes: Vec<u8>,
        yes: BlockId,
        no: BlockId,
    },
    Jump(BlockId),
    Branch {
        source: Place,
        yes: BlockId,
        no: BlockId,
    },
    Variant {
        source: Place,
        discriminant: Discriminant,
        yes: BlockId,
        no: BlockId,
    },
    Equal {
        source: Place,
        kind: ValueKind,
        bits: u64,
        yes: BlockId,
        no: BlockId,
    },
    Return(Option<SlotId>),
    /// A constant scalar operand materializes in the caller's reserved output.
    /// Ordinary owned/acquired operands keep their existing storage binding.
    ReturnScalar { value: SlotId, kind: ValueKind, layout: Layout },
    /// Fatal failure of a source guarantee. No runtime proof state is needed.
    GuaranteeFailed(crate::ast::Span),
    Unreachable,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedInstruction {
    pub node: NodeId,
    pub span: Span,
    pub instruction: Instruction,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub instructions: Vec<LocatedInstruction>,
    pub terminator: Terminator,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredFunction {
    pub unstarted: Vec<(ComponentLayout, usize)>,
    pub abandoned: Vec<Option<usize>>,
    pub is_send: bool,
    pub return_type: crate::types::TypeId,
    pub frame: Layout,
    pub captures: Vec<ComponentLayout>,
    pub snapshots: std::collections::BTreeMap<(NodeId, usize), ComponentLayout>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// Draft-only type projections, discarded after specialization.
    pub(crate) types: std::collections::BTreeMap<SlotId, crate::types::TypeId>,
    /// Return block to terminal continuation. Empty for single-exit sync calls.
    pub exits: std::collections::BTreeMap<BlockId, usize>,
    pub(crate) entry_metadata: Vec<Instruction>,
    pub deferred: Option<DeferredFunction>,
    pub access: AccessContract,
    pub key: BodyKey,
    pub entry: BlockId,
    pub parameters: Vec<SlotId>,
    pub descriptor: Option<SlotId>,
    /// Draft recipes consumed by cleanup scheduling before IR publication.
    pub cleanup_inputs: Vec<Disposition>,
    pub slots: usize,
    pub allocations: Vec<Allocation>,
    pub resources: Vec<Resource>,
    pub prologue: Vec<usize>,
    pub resource_slots: usize,
    pub requirements: Vec<usize>,
    pub requirement_resources: Vec<CallbackResource>,
    pub blocks: Vec<Block>,
    pub return_kind: ValueKind,
    pub return_layout: Layout,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalizerCleanup {
    pub function: usize,
    pub attachments: Vec<CallbackResource>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackSize {
    Fixed(u64),
    CallerCapacity { fallback: Option<u64> },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackResource {
    pub id: usize,
    pub size: CallbackSize,
    pub alignment: u64,
    pub tail: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceFinalizer {
    pub element: crate::types::TypeId,
    pub stride: u64,
    pub alignment: u64,
    pub cell: Option<ComponentLayout>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finalizer {
    pub id: usize,
    /// Child destructor symbols in field order. A plan with a restituted
    /// child simply omits the corresponding field.
    pub children: Vec<usize>,
    pub deferred: bool,
    pub ty: crate::types::TypeId,
    pub cleanup: Option<FinalizerCleanup>,
    pub fields: Vec<(ComponentLayout, Option<Discriminant>)>,
    pub sequence: Option<SequenceFinalizer>,
}
#[derive(Clone, Debug)]
pub(crate) struct Export {
    pub function: usize,
    pub name: String,
    pub owner: Option<String>,
    pub inputs: Vec<ExportType>,
    pub output: ExportResult,
}

#[derive(Clone, Debug)]
pub(crate) enum ExportType {
    Scalar(ast::BuiltinTypeKind),
    Nominal(String),
}

#[derive(Clone, Debug)]
pub(crate) enum ExportResult {
    Unit,
    Static(ExportType),
    Address(ExportType, Layout),
}

#[derive(Clone, Debug)]
pub(crate) struct Library {
    pub namespace: String,
    pub exports: Vec<Export>,
}

#[derive(Clone, Debug)]
pub struct BackendInfo {
    pub(crate) library: Option<Library>,
    pub(crate) constants: Arc<ConstantInfo>,
    pub target: Target,
    pub runtime: crate::runtime::RuntimeConfig,
    pub entry: usize,
    pub functions: Vec<Function>,
    pub finalizers: Vec<Finalizer>,
}
impl BackendInfo {
    pub(crate) fn inspection(&self) -> impl std::fmt::Debug + '_ {
        struct View<'a>(&'a BackendInfo);
        impl std::fmt::Debug for View<'_> {
            fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let x = self.0;
                out.debug_struct("ExecutableIrOutput")
                    .field("upstream", &"constants output")
                    .field("target", &x.target)
                    .field("runtime", &x.runtime)
                    .field("library", &x.library)
                    .field("entry", &x.entry)
                    .field("functions", &x.functions)
                    .field("finalizers", &x.finalizers)
                    .finish()
            }
        }
        View(self)
    }
    /// Self-contained emission from saved IR, without requesting AST/type/memory work.
    pub fn library_header(&self) -> Option<String> {
        self.library.as_ref().map(cpp::header)
    }
    pub fn emit_cpp(&self) -> String {
        cpp::emit(self)
    }
}
