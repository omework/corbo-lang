//! C++ generation from the verified PostAST and its physical memory plan.
//!
//! `translate` builds a typed C++ IR from `PlannedPostAst`; `emit` only renders
//! that IR. No AST, token or source-text access is permitted in this module.

use crate::{cpp_ir, memory_plan, post_ast::*};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct CppTranslationUnit {
    pub ir: cpp_ir::TranslationUnit,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CppBackendError {
    InvalidMemoryPlan(String),
    MissingEntryPoint,
    MissingFunctionBody(FunctionInstanceId),
    MissingLayout(TypeId),
    RuntimeSizedLayout(TypeId),
    MissingResultLayout(FunctionInstanceId),
    MissingFieldLayout {
        ty: TypeId,
        field: FieldId,
    },
    MissingPredicateRepresentation(PredicateId),
    MissingConstantRepresentation(ValueId),
    MissingPlaceRepresentation(PlaceId),
    MissingPositionRepresentation {
        ty: TypeId,
        position: PositionSelector,
    },
    MissingOperationRepresentation {
        operation: OperationId,
        representation: &'static str,
    },
}

pub fn emit(program: &PlannedPostAst) -> Result<CppTranslationUnit, Vec<CppBackendError>> {
    let ir = translate(program)?;
    let source = cpp_ir::render(&ir);
    Ok(CppTranslationUnit { ir, source })
}

pub fn translate(
    program: &PlannedPostAst,
) -> Result<cpp_ir::TranslationUnit, Vec<CppBackendError>> {
    Backend::new(program).translate()
}

struct Backend<'a> {
    planned: &'a PlannedPostAst,
    post: &'a PostAst,
    layouts: HashMap<TypeId, &'a TypeLayout>,
    errors: Vec<CppBackendError>,
}

impl<'a> Backend<'a> {
    fn new(planned: &'a PlannedPostAst) -> Self {
        let post = &planned.checked_flow.semantics.semantics.post_ast;
        let layouts = planned
            .layouts
            .layouts
            .iter()
            .map(|layout| (layout.ty, layout))
            .collect();
        Self {
            planned,
            post,
            layouts,
            errors: Vec::new(),
        }
    }

    fn translate(mut self) -> Result<cpp_ir::TranslationUnit, Vec<CppBackendError>> {
        if let Err(errors) = memory_plan::validate(self.planned) {
            self.errors.extend(
                errors
                    .into_iter()
                    .map(|error| CppBackendError::InvalidMemoryPlan(error.0)),
            );
        }
        let Some(entry) = self.post.entry_point else {
            self.errors.push(CppBackendError::MissingEntryPoint);
            return Err(self.errors);
        };

        let mut generated = Vec::new();
        generated.extend(self.runtime_helpers());
        generated.extend(self.type_representations());
        generated.extend(self.function_declarations());
        generated.extend(self.destructor_declarations());
        generated.extend(self.function_definitions());
        generated.extend(self.destructor_definitions());

        let mut declarations = vec![cpp_ir::Declaration::Namespace(cpp_ir::Namespace {
            name: "corbo_generated".to_owned(),
            declarations: generated,
        })];
        if let Some(main) = self.entry_definition(entry) {
            declarations.push(cpp_ir::Declaration::Function(main));
        }
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        Ok(cpp_ir::TranslationUnit {
            includes: vec![
                cpp_ir::Include::System("bit"),
                cpp_ir::Include::System("cstddef"),
                cpp_ir::Include::System("cstdint"),
                cpp_ir::Include::System("cstring"),
                cpp_ir::Include::Local("corbo_runtime.hpp".to_owned()),
            ],
            declarations,
        })
    }

    fn runtime_helpers(&self) -> Vec<cpp_ir::Declaration> {
        vec![cpp_ir::Declaration::Verbatim(
            "static inline std::size_t corbo_align_size(std::size_t value, std::size_t alignment) {\n    const std::size_t mask = alignment - 1;\n    return (value + mask) & ~mask;\n}\nstatic inline std::size_t corbo_max_size(std::size_t left, std::size_t right) {\n    return left > right ? left : right;\n}\nstatic inline void corbo_store_pointer(void* destination, void* pointer) {\n    std::memcpy(destination, &pointer, sizeof(pointer));\n}\nstatic inline void* corbo_load_pointer(const void* source) {\n    void* pointer = nullptr;\n    std::memcpy(&pointer, source, sizeof(pointer));\n    return pointer;\n}\nstatic inline std::uint64_t corbo_read_discriminant(const void* value, std::size_t bytes) {\n    std::uint64_t result = 0;\n    std::memcpy(&result, value, bytes);\n    return result;\n}\nstatic inline void corbo_write_discriminant(void* value, std::size_t bytes, std::uint64_t discriminant) {\n    std::memcpy(value, &discriminant, bytes);\n}"
                .to_owned(),
        )]
    }

    /// Exhaustive type mapping. ABI size/alignment comes only from the plan.
    fn type_representations(&mut self) -> Vec<cpp_ir::Declaration> {
        let mut declarations = Vec::new();
        let planned_types = self
            .planned
            .layouts
            .layouts
            .iter()
            .map(|layout| layout.ty)
            .collect::<Vec<_>>();
        for ty in planned_types {
            let resolved = &self.post.types.entries[ty.0 as usize];
            let name = type_name(resolved.id);
            let declaration = match &resolved.kind {
                TypeDefinition::Numeric(number) => {
                    Some(cpp_ir::Declaration::TypeAlias(cpp_ir::TypeAlias {
                        name,
                        target: numeric_type(*number),
                    }))
                }
                TypeDefinition::Boolean => {
                    Some(cpp_ir::Declaration::TypeAlias(cpp_ir::TypeAlias {
                        name,
                        target: cpp_ir::Type::Bool,
                    }))
                }
                TypeDefinition::Never | TypeDefinition::Parameter(_) | TypeDefinition::StrData => {
                    None
                }
                TypeDefinition::ContractFuture { .. }
                | TypeDefinition::NumericConversionError
                | TypeDefinition::Unit
                | TypeDefinition::Utf8View
                | TypeDefinition::Nominal { .. }
                | TypeDefinition::Reference { .. }
                | TypeDefinition::Tuple(_)
                | TypeDefinition::Array { .. }
                | TypeDefinition::Slice { .. }
                | TypeDefinition::Callable(_)
                | TypeDefinition::Closure { .. }
                | TypeDefinition::Future { .. }
                | TypeDefinition::Allocation { .. }
                | TypeDefinition::GrowingSequence { .. }
                | TypeDefinition::KeyedCollection { .. }
                | TypeDefinition::GrowingString
                | TypeDefinition::InlineUtf8 { .. }
                | TypeDefinition::ExecutionHandle { .. }
                | TypeDefinition::Pool { .. } => self.layout_record(resolved.id),
            };
            if let Some(declaration) = declaration {
                declarations.push(declaration);
            }
        }
        declarations
    }

    fn layout_record(&mut self, ty: TypeId) -> Option<cpp_ir::Declaration> {
        let Some(layout) = self.layouts.get(&ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return None;
        };
        let LayoutSize::Fixed(size) = layout.size else {
            self.errors.push(CppBackendError::RuntimeSizedLayout(ty));
            return None;
        };
        Some(cpp_ir::Declaration::Record(cpp_ir::Record {
            name: type_name(ty),
            alignment: Some(layout.alignment),
            fields: vec![cpp_ir::Field {
                name: "storage".to_owned(),
                ty: cpp_ir::Type::Array {
                    element: Box::new(cpp_ir::Type::Char),
                    length: size.max(1),
                },
                initializer: None,
            }],
        }))
    }

    fn function_declarations(&self) -> Vec<cpp_ir::Declaration> {
        self.post
            .declarations
            .instances
            .iter()
            .filter(|instance| instance.body.is_some())
            .map(|instance| cpp_ir::Declaration::Function(function_shell(instance.id, None)))
            .collect()
    }

    fn function_definitions(&mut self) -> Vec<cpp_ir::Declaration> {
        let bodies = self.post.bodies.clone();
        bodies
            .into_iter()
            .filter_map(|body| {
                let BodyOwner::Instance(instance) = body.owner else {
                    return None;
                };
                Some(cpp_ir::Declaration::Function(
                    self.function(instance, &body),
                ))
            })
            .collect()
    }

    fn destructor_declarations(&self) -> Vec<cpp_ir::Declaration> {
        self.post
            .contracts
            .destructors
            .iter()
            .map(|destructor| {
                cpp_ir::Declaration::Function(cpp_ir::Function {
                    linkage: cpp_ir::Linkage::Internal,
                    result: cpp_ir::Type::Void,
                    name: destructor_name(destructor.id),
                    parameters: vec![cpp_ir::Parameter {
                        ty: cpp_ir::Type::Void.pointer_to(true),
                        name: "value".to_owned(),
                    }],
                    body: None,
                })
            })
            .collect()
    }

    fn destructor_definitions(&mut self) -> Vec<cpp_ir::Declaration> {
        self.post
            .contracts
            .destructors
            .clone()
            .into_iter()
            .map(|destructor| {
                let mut statements = self.call_hook_at(
                    cpp_ir::Expression::Name("value".to_owned()),
                    destructor.hook,
                    format!("drop_arguments_type_{}", destructor.id.0),
                );
                statements.extend(self.destroy_type_body(&destructor));
                cpp_ir::Declaration::Function(cpp_ir::Function {
                    linkage: cpp_ir::Linkage::Internal,
                    result: cpp_ir::Type::Void,
                    name: destructor_name(destructor.id),
                    parameters: vec![cpp_ir::Parameter {
                        ty: cpp_ir::Type::Void.pointer_to(true),
                        name: "value".to_owned(),
                    }],
                    body: Some(cpp_ir::Block { statements }),
                })
            })
            .collect()
    }

    fn destroy_type_body(&mut self, destructor: &DestructorDefinition) -> Vec<cpp_ir::Statement> {
        let raw = cpp_ir::Expression::Name("value".to_owned());
        match self.post.types.entries[destructor.ty.0 as usize].kind {
            TypeDefinition::GrowingSequence { .. } | TypeDefinition::GrowingString => {
                return vec![expression_call(
                    "corbo_region_drop",
                    vec![reinterpret_pointer("corbo_region", raw)],
                )];
            }
            TypeDefinition::KeyedCollection { .. } => {
                return vec![expression_call(
                    "corbo_map_drop",
                    vec![reinterpret_pointer("corbo_map", raw)],
                )];
            }
            TypeDefinition::Pool { .. } => {
                return vec![expression_call(
                    "corbo_pool_drop",
                    vec![reinterpret_pointer("corbo_pool", raw)],
                )];
            }
            TypeDefinition::Allocation { .. } => {
                let mut statements = Vec::new();
                if let Some(component) = destructor
                    .owned_components
                    .iter()
                    .find(|component| component.position == PositionSelector::AllocationContent)
                {
                    let layout = self.layouts.get(&destructor.ty).copied();
                    if let Some(NativeDescriptorLayout::Allocation { slot, .. }) =
                        layout.and_then(|layout| layout.native.clone())
                    {
                        statements.push(expression_call(
                            &destructor_name(component.destructor),
                            vec![cpp_ir::Expression::Call {
                                callee: Box::new(cpp_ir::Expression::Name(
                                    "corbo_load_pointer".to_owned(),
                                )),
                                arguments: vec![byte_offset(
                                    cpp_ir::Expression::Name("value".to_owned()),
                                    slot,
                                )],
                            }],
                        ));
                    }
                }
                statements.push(expression_call(
                    "corbo_allocation_drop",
                    vec![reinterpret_pointer("corbo_allocation", raw)],
                ));
                return statements;
            }
            _ => {}
        }

        let mut statements = Vec::new();
        for component in &destructor.owned_components {
            if let PositionSelector::AllElements { length } = component.position {
                let Some(sequence) = self
                    .layouts
                    .get(&destructor.ty)
                    .and_then(|layout| layout.sequence.clone())
                else {
                    self.errors
                        .push(CppBackendError::MissingPositionRepresentation {
                            ty: destructor.ty,
                            position: component.position.clone(),
                        });
                    continue;
                };
                let count = length.unwrap_or(sequence.length);
                let index = format!(
                    "destroy_index_{}_{}",
                    destructor.id.0, component.destructor.0
                );
                statements.push(cpp_ir::Statement::Declare {
                    ty: cpp_ir::Type::Size,
                    name: index.clone(),
                    initializer: Some(cpp_ir::Expression::Unsigned(0)),
                });
                statements.push(cpp_ir::Statement::While {
                    condition: cpp_ir::Expression::Binary {
                        operator: cpp_ir::BinaryOperator::Less,
                        left: Box::new(cpp_ir::Expression::Name(index.clone())),
                        right: Box::new(cpp_ir::Expression::Unsigned(count as u128)),
                    },
                    body: cpp_ir::Block {
                        statements: vec![
                            expression_call(
                                &destructor_name(component.destructor),
                                vec![cpp_ir::Expression::ByteOffset {
                                    base: Box::new(cpp_ir::Expression::Name("value".to_owned())),
                                    bytes: Box::new(cpp_ir::Expression::Binary {
                                        operator: cpp_ir::BinaryOperator::Multiply,
                                        left: Box::new(cpp_ir::Expression::Name(index.clone())),
                                        right: Box::new(cpp_ir::Expression::Unsigned(
                                            sequence.stride as u128,
                                        )),
                                    }),
                                }],
                            ),
                            cpp_ir::Statement::Assign {
                                destination: cpp_ir::Expression::Name(index.clone()),
                                source: cpp_ir::Expression::Binary {
                                    operator: cpp_ir::BinaryOperator::Add,
                                    left: Box::new(cpp_ir::Expression::Name(index.clone())),
                                    right: Box::new(cpp_ir::Expression::Unsigned(1)),
                                },
                            },
                        ],
                    },
                });
                continue;
            }
            if matches!(component.position, PositionSelector::AllKeys) {
                self.errors
                    .push(CppBackendError::MissingPositionRepresentation {
                        ty: destructor.ty,
                        position: component.position.clone(),
                    });
                continue;
            }
            let Some(offset) = self.component_offset(
                destructor.ty,
                match component.position {
                    PositionSelector::VariantField { variant, .. } => Some(variant),
                    _ => None,
                },
                &component.position,
            ) else {
                continue;
            };
            let call = expression_call(
                &destructor_name(component.destructor),
                vec![byte_offset(
                    cpp_ir::Expression::Name("value".to_owned()),
                    offset,
                )],
            );
            statements.push(self.destructor_guard(component.guard, destructor.ty, call));
        }
        statements
    }

    fn destructor_guard(
        &mut self,
        guard: PredicateId,
        ty: TypeId,
        statement: cpp_ir::Statement,
    ) -> cpp_ir::Statement {
        match self.post.execution.predicates[guard.0 as usize].kind {
            PredicateKind::Always => statement,
            PredicateKind::DestructorVariant { variant, .. } => {
                let Some(layout) = self.layouts.get(&ty).copied() else {
                    self.errors.push(CppBackendError::MissingLayout(ty));
                    return statement;
                };
                let Some(enumeration) = &layout.variant else {
                    self.errors
                        .push(CppBackendError::MissingPredicateRepresentation(guard));
                    return statement;
                };
                let discriminant = enumeration
                    .variants
                    .iter()
                    .find(|candidate| candidate.variant == variant)
                    .map(|candidate| candidate.discriminant)
                    .unwrap_or(u64::MAX);
                cpp_ir::Statement::If {
                    condition: cpp_ir::Expression::Binary {
                        operator: cpp_ir::BinaryOperator::Equal,
                        left: Box::new(cpp_ir::Expression::Call {
                            callee: Box::new(cpp_ir::Expression::Name(
                                "corbo_read_discriminant".to_owned(),
                            )),
                            arguments: vec![
                                cpp_ir::Expression::Name("value".to_owned()),
                                cpp_ir::Expression::Unsigned(
                                    enumeration.discriminant_bytes as u128,
                                ),
                            ],
                        }),
                        right: Box::new(cpp_ir::Expression::Unsigned(discriminant as u128)),
                    },
                    then_block: cpp_ir::Block {
                        statements: vec![statement],
                    },
                    else_block: None,
                }
            }
            _ => {
                self.errors
                    .push(CppBackendError::MissingPredicateRepresentation(guard));
                statement
            }
        }
    }

    fn function(&mut self, instance: FunctionInstanceId, body: &FunctionBody) -> cpp_ir::Function {
        let mut statements = Vec::new();
        for storage in &self.planned.storage.values {
            if storage.layout.is_some() {
                statements.push(cpp_ir::Statement::Declare {
                    ty: cpp_ir::Type::Void.pointer_to(true),
                    name: value_name(storage.value),
                    initializer: Some(cpp_ir::Expression::Null),
                });
            }
        }
        for binding in self.bindings_for_body(body.id) {
            statements.push(cpp_ir::Statement::Declare {
                ty: cpp_ir::Type::Void.pointer_to(true),
                name: binding_name(binding.id),
                initializer: Some(cpp_ir::Expression::Null),
            });
        }
        for evaluated in &self.post.objects.evaluated_places {
            if body
                .operations
                .iter()
                .any(|operation| operation.site().id == evaluated.produced_by)
            {
                statements.push(cpp_ir::Statement::Declare {
                    ty: cpp_ir::Type::Void.pointer_to(true),
                    name: evaluated_name(evaluated.id),
                    initializer: Some(cpp_ir::Expression::Null),
                });
            }
        }
        let scope_ids = self
            .scopes_for_body(body.id)
            .into_iter()
            .map(|scope| scope.id)
            .collect::<Vec<_>>();
        for scope in scope_ids {
            let initializer = if matches!(
                self.post.scopes.entries[scope.0 as usize].entry,
                ScopeEntry::Child { .. }
            ) {
                // The physical entry expression may depend on values produced
                // before EnterScope.  Evaluate it at that resolved event, not
                // at function prologue time.
                cpp_ir::Expression::Unsigned(0)
            } else {
                self.scope_entry_cursor(scope)
            };
            statements.push(cpp_ir::Statement::Declare {
                ty: cpp_ir::Type::Size,
                name: scope_cursor_name(scope),
                initializer: Some(initializer),
            });
        }
        for counter in &self.planned.storage.iteration_counters {
            let used = body.operations.iter().any(|operation| {
                matches!(operation, Operation::IterationIndex(index) if index.coordinate == counter.coordinate)
            });
            if used {
                statements.push(cpp_ir::Statement::Declare {
                    ty: cpp_ir::Type::Size,
                    name: iteration_name(counter.coordinate),
                    initializer: Some(cpp_ir::Expression::Unsigned(0)),
                });
            }
        }
        for class in self
            .planned
            .storage
            .region_classes
            .iter()
            .filter(|class| self.scope_belongs_to_body(class.declaring_scope, body.id))
        {
            statements.push(cpp_ir::Statement::Declare {
                ty: cpp_ir::Type::Named("corbo_region_band".to_owned()).pointer_to(true),
                name: region_mark_name(class.id),
                initializer: Some(cpp_ir::Expression::Null),
            });
        }
        statements.extend(self.bind_external_storage(instance, body));
        let entry_timeline = self.post.execution.branches[body.root_branch.0 as usize].timeline;
        let entry = self.post.execution.timelines[entry_timeline.0 as usize]
            .entries
            .first;
        statements.push(cpp_ir::Statement::Goto(moment_label(entry)));
        let moments = self
            .post
            .execution
            .execution_moments
            .iter()
            .filter(|moment| moment.body == body.id)
            .cloned()
            .collect::<Vec<_>>();
        for moment in moments {
            statements.push(cpp_ir::Statement::Label(moment_label(moment.id)));
            statements.extend(self.enter_region_classes(moment.id));
            statements.extend(self.storage_at(moment.id));
            let operation = body
                .operations
                .iter()
                .find(|operation| operation.site().id == moment.operation)
                .cloned();
            if let Some(operation) = operation {
                statements.extend(self.operation_at(&operation, moment.id));
            }
            statements.extend(self.route(&moment));
        }
        statements.push(cpp_ir::Statement::Return(None));
        function_shell(instance, Some(cpp_ir::Block { statements }))
    }

    fn bind_external_storage(
        &mut self,
        instance: FunctionInstanceId,
        body: &FunctionBody,
    ) -> Vec<cpp_ir::Statement> {
        let mut statements = Vec::new();
        let signature = &self.post.declarations.signatures[self.post.declarations.instances
            [instance.0 as usize]
            .signature
            .0 as usize];
        for storage in &self.planned.storage.values {
            let value = &self.post.values.entries[storage.value.0 as usize];
            for alternative in
                std::iter::once(&storage.alternatives.first).chain(&storage.alternatives.rest)
            {
                match alternative.kind {
                    ValueStorageKind::Parameter { binding } => {
                        let position = signature.parameters.iter().position(|parameter| {
                            matches!(parameter.identity, ParameterIdentity::Named { binding: candidate, .. } if candidate == binding)
                        });
                        if let Some(position) = position {
                            statements.push(cpp_ir::Statement::Assign {
                                destination: cpp_ir::Expression::Name(value_name(value.id)),
                                source: cpp_ir::Expression::Index {
                                    base: Box::new(cpp_ir::Expression::Name(
                                        "arguments".to_owned(),
                                    )),
                                    index: Box::new(cpp_ir::Expression::Unsigned(position as u128)),
                                },
                            });
                            statements.push(cpp_ir::Statement::Assign {
                                destination: cpp_ir::Expression::Name(binding_name(binding)),
                                source: cpp_ir::Expression::Name(value_name(value.id)),
                            });
                        }
                    }
                    ValueStorageKind::Capture { record, field } => {
                        if body.environment == Some(record) {
                            let record_ty = self.post.contracts.captures[record.0 as usize].ty;
                            if let Some(offset) = self.field_offset(record_ty, field) {
                                let address = byte_offset(
                                    cpp_ir::Expression::Name("environment".to_owned()),
                                    offset,
                                );
                                statements.push(cpp_ir::Statement::Assign {
                                    destination: cpp_ir::Expression::Name(value_name(value.id)),
                                    source: address,
                                });
                                if let Some(binding) = self.post.scopes.bindings.iter().find(|binding| {
                                    matches!(binding.introduced, BindingIntroduction::Capture { record: candidate, field: candidate_field } if candidate == record && candidate_field == field)
                                    && self.scope_belongs_to_body(binding.scope, body.id)
                                }) {
                                    statements.push(cpp_ir::Statement::Assign {
                                        destination: cpp_ir::Expression::Name(binding_name(binding.id)),
                                        source: cpp_ir::Expression::Name(value_name(value.id)),
                                    });
                                }
                            }
                        }
                    }
                    ValueStorageKind::Constant => {
                        statements.extend(self.bind_constant(value));
                    }
                    ValueStorageKind::Reservation(_)
                    | ValueStorageKind::Alias { .. }
                    | ValueStorageKind::SelectAlias { .. }
                    | ValueStorageKind::Temporary { .. }
                    | ValueStorageKind::None(_) => {}
                }
            }
        }
        statements
    }

    fn storage_at(&mut self, moment: ExecutionMomentId) -> Vec<cpp_ir::Statement> {
        let mut statements = Vec::new();
        for storage in &self.planned.storage.values {
            for alternative in
                std::iter::once(&storage.alternatives.first).chain(&storage.alternatives.rest)
            {
                match alternative.kind {
                    ValueStorageKind::Alias { source, bound_at } if bound_at == moment => {
                        let assignment = cpp_ir::Statement::Assign {
                            destination: cpp_ir::Expression::Name(value_name(storage.value)),
                            source: cpp_ir::Expression::Name(value_name(source)),
                        };
                        statements.push(self.guarded(alternative.guard, assignment));
                        continue;
                    }
                    ValueStorageKind::SelectAlias {
                        predicate,
                        when_true,
                        when_false,
                        bound_at,
                    } if bound_at == moment => {
                        let assignment = cpp_ir::Statement::Assign {
                            destination: cpp_ir::Expression::Name(value_name(storage.value)),
                            source: cpp_ir::Expression::Conditional {
                                condition: Box::new(self.predicate(predicate)),
                                when_true: Box::new(cpp_ir::Expression::Name(value_name(
                                    when_true,
                                ))),
                                when_false: Box::new(cpp_ir::Expression::Name(value_name(
                                    when_false,
                                ))),
                            },
                        };
                        statements.push(self.guarded(alternative.guard, assignment));
                        continue;
                    }
                    _ => {}
                }
                let allocation = match alternative.kind {
                    ValueStorageKind::Temporary {
                        start,
                        end,
                        allocated_at,
                        ..
                    } if allocated_at == moment => Some((start, end)),
                    ValueStorageKind::Reservation(reservation) => self
                        .planned
                        .reservations
                        .iter()
                        .find(|assignment| {
                            assignment.reservation == reservation
                                && assignment.reserved_at == moment
                                && self
                                    .planned
                                    .checked_flow
                                    .semantics
                                    .finals
                                    .iter()
                                    .find(|final_| final_.id == assignment.destination)
                                    .is_some_and(|final_| final_.value == storage.value)
                        })
                        .map(|_| {
                            let plan = &self.planned.storage.reservations[reservation.0 as usize];
                            (plan.start, plan.end)
                        }),
                    _ => None,
                };
                let Some((start, end)) = allocation else {
                    continue;
                };
                let start = self.cursor_expression(start);
                let end = self.cursor_expression(end);
                let binding = cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(value_name(storage.value)),
                    source: cpp_ir::Expression::ByteOffset {
                        base: Box::new(cpp_ir::Expression::Member {
                            base: Box::new(cpp_ir::Expression::Name(
                                "corbo_fixed_stack".to_owned(),
                            )),
                            member: "base".to_owned(),
                            through_pointer: false,
                        }),
                        bytes: Box::new(start),
                    },
                };
                statements.push(self.guarded(alternative.guard, binding));
                statements.push(cpp_ir::Statement::Expression(cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name(
                        "corbo_datastack_commit".to_owned(),
                    )),
                    arguments: vec![
                        cpp_ir::Expression::Unary {
                            operator: cpp_ir::UnaryOperator::AddressOf,
                            operand: Box::new(cpp_ir::Expression::Name(
                                "corbo_fixed_stack".to_owned(),
                            )),
                        },
                        end.clone(),
                    ],
                }));
                statements.push(cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Member {
                        base: Box::new(cpp_ir::Expression::Name("corbo_fixed_stack".to_owned())),
                        member: "cursor".to_owned(),
                        through_pointer: false,
                    },
                    source: cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_max_size".to_owned())),
                        arguments: vec![
                            cpp_ir::Expression::Member {
                                base: Box::new(cpp_ir::Expression::Name(
                                    "corbo_fixed_stack".to_owned(),
                                )),
                                member: "cursor".to_owned(),
                                through_pointer: false,
                            },
                            end,
                        ],
                    },
                });
            }
        }
        statements
    }

    fn guarded(&mut self, guard: PredicateId, statement: cpp_ir::Statement) -> cpp_ir::Statement {
        if matches!(
            self.post.execution.predicates[guard.0 as usize].kind,
            PredicateKind::Always
        ) {
            statement
        } else {
            cpp_ir::Statement::If {
                condition: self.predicate(guard),
                then_block: cpp_ir::Block {
                    statements: vec![statement],
                },
                else_block: None,
            }
        }
    }

    /// Exhaustive operation gate. Implemented representations produce typed
    /// C++ IR; missing ones fail compilation and can never be silently skipped.
    fn operation(&mut self, operation: &Operation) -> Vec<cpp_ir::Statement> {
        match operation {
            Operation::CreatePool(value) => self.create_pool(value),
            Operation::NativeOperation(value) => self.native_operation(value),
            Operation::CreateClosure(value) => self.create_closure(value),
            Operation::AdaptCallable(value) => self.adapt_callable(value),
            Operation::CallableCall(value) => self.call_callable(value),
            Operation::IntegerLiteral(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: match value.value {
                    IntegerConstant::Signed(number) => cpp_ir::Expression::Signed(number),
                    IntegerConstant::Unsigned(number) => cpp_ir::Expression::Unsigned(number),
                },
            }],
            Operation::FloatLiteral(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: match value.value {
                    FloatConstant::F32Bits(bits) => cpp_ir::Expression::FloatBits {
                        bits: bits as u64,
                        width: 32,
                    },
                    FloatConstant::F64Bits(bits) => {
                        cpp_ir::Expression::FloatBits { bits, width: 64 }
                    }
                },
            }],
            Operation::BooleanLiteral(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: cpp_ir::Expression::Boolean(value.value),
            }],
            Operation::CopyPrimitive(value) => self.copy_value(value.result, value.source),
            Operation::CopyEligibleEnum(value) => self.copy_value(value.result, value.source),
            Operation::MoveValue(value) => self.materialize_transfer(value.result, value.value),
            Operation::ForwardResult(value) => {
                self.materialize_transfer(value.destination, value.source)
            }
            Operation::ParametricTransfer(value) => self.materialize_parametric_transfer(value),
            Operation::MergeValue(value) => self.materialize_guarded_transfers(
                value.result,
                &std::iter::once(value.incoming.first.clone())
                    .chain(value.incoming.rest.clone())
                    .collect::<Vec<_>>(),
            ),
            Operation::LoopParameter(value) => {
                // Stable loop storage is populated by the physical transfers
                // attached to incoming execution edges.
                vec![cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(binding_name(value.binding)),
                    source: cpp_ir::Expression::Name(value_name(value.result)),
                }]
            }
            Operation::ReceiveValue(value) => {
                let mut statements = self.materialize_transfer(value.result, value.source);
                statements.push(cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(binding_name(value.receiver)),
                    source: cpp_ir::Expression::Name(value_name(value.result)),
                });
                statements
            }
            Operation::InitializeBinding(value) => vec![cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Name(binding_name(value.binding)),
                source: cpp_ir::Expression::Name(value_name(value.value)),
            }],
            Operation::ReadValue(value) => {
                self.copy_from_pointer(value.result, evaluated_name(value.source))
            }
            Operation::EvaluatePlace(value) => match self.place_address(value.place) {
                Some(address) => vec![cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(evaluated_name(value.result)),
                    source: address,
                }],
                None => Vec::new(),
            },
            Operation::Assign(value) => self.copy_to_pointer(value.target, value.value),
            Operation::BorrowShared(value) => self.store_reference(value.result, value.source),
            Operation::BorrowMutable(value) => self.store_reference(value.result, value.source),
            Operation::ReborrowShared(value) => self.store_reference(value.result, value.source),
            Operation::ReborrowMutable(value) => self.store_reference(value.result, value.source),
            Operation::Add(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Add,
            ),
            Operation::Subtract(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Subtract,
            ),
            Operation::Multiply(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Multiply,
            ),
            Operation::Divide(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Divide,
            ),
            Operation::Remainder(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Remainder,
            ),
            Operation::BitAnd(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::BitAnd,
            ),
            Operation::BitOr(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::BitOr,
            ),
            Operation::BitXor(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::BitXor,
            ),
            Operation::ShiftLeft(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::ShiftLeft,
            ),
            Operation::ShiftRight(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::ShiftRight,
            ),
            Operation::Less(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Less,
            ),
            Operation::LessEqual(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::LessEqual,
            ),
            Operation::Greater(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::Greater,
            ),
            Operation::GreaterEqual(value) => self.binary(
                value.result,
                value.left,
                value.right,
                cpp_ir::BinaryOperator::GreaterEqual,
            ),
            Operation::Equal(value) => {
                self.byte_equality(value.result, value.left, value.right, false)
            }
            Operation::NotEqual(value) => {
                self.byte_equality(value.result, value.left, value.right, true)
            }
            Operation::Negate(value) => {
                self.unary(value.result, value.operand, cpp_ir::UnaryOperator::Negate)
            }
            Operation::BooleanNot(value) => self.unary(
                value.result,
                value.operand,
                cpp_ir::UnaryOperator::LogicalNot,
            ),
            Operation::BitNot(value) => {
                self.unary(value.result, value.operand, cpp_ir::UnaryOperator::BitNot)
            }
            Operation::PatternMatches(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: self.pattern_test(value.subject, &value.test),
            }],
            Operation::IterationIndex(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: cpp_ir::Expression::Name(iteration_name(value.coordinate)),
            }],
            Operation::NumericCast(value) => vec![cpp_ir::Statement::Assign {
                destination: self.typed_value(value.result),
                source: cpp_ir::Expression::Cast {
                    ty: numeric_type(value.target),
                    value: Box::new(self.typed_value(value.source)),
                },
            }],
            Operation::ProjectField(value) => {
                self.project_field(value.base, value.field, value.result)
            }
            Operation::ProjectTupleField(value) => {
                self.project_tuple(value.base, value.position, value.result)
            }
            Operation::IndexPlace(value) => self.index_place(value),
            Operation::SequenceLength(value) => self.sequence_length(value),
            Operation::SlicePlace(value) => self.slice_place(value),
            Operation::SliceView(value) => self.slice_view(value),
            Operation::Dereference(value) => vec![cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Name(evaluated_name(value.result)),
                source: cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                    arguments: vec![cpp_ir::Expression::Name(value_name(value.source))],
                },
            }],
            Operation::ConstructStruct(value) => {
                self.construct(value.result, value.ty, None, &value.components)
            }
            Operation::ConstructTuple(value) => {
                self.construct(value.result, value.ty, None, &value.components)
            }
            Operation::ConstructArray(value) => {
                self.construct(value.result, value.ty, None, &value.components)
            }
            Operation::ConstructEnum(value) => self.construct(
                value.result,
                value.ty,
                Some(value.variant),
                &value.components,
            ),
            Operation::RepeatArray(value) => self.repeat_array(value),
            Operation::ExtractTupleField(value) => self.extract_tuple(value),
            Operation::ExtractVariantField(value) => self.extract_variant(value),
            Operation::DirectCall(value) => {
                self.call_function(value.site.id, value.target, &value.arguments, value.result)
            }
            Operation::ExternalCall(value) => self.call_function(
                value.site.id,
                value.target.function,
                &value.arguments,
                value.result,
            ),
            Operation::MethodCall(value) => match value.target.target {
                MethodTarget::Concrete(target) => {
                    self.call_function(value.site.id, target, &value.arguments, value.result)
                }
                _ => {
                    self.errors
                        .push(CppBackendError::MissingOperationRepresentation {
                            operation: value.site.id,
                            representation: "non-concrete MethodCall",
                        });
                    Vec::new()
                }
            },
            Operation::ReturnControl(value) => {
                let mut statements = self.copy_value_to_expression(
                    cpp_ir::Expression::Name("output".to_owned()),
                    value.value,
                );
                statements.extend(self.cleanup(value.exit));
                for exit in &value.outer_exits {
                    statements.extend(self.cleanup(*exit));
                }
                statements.push(cpp_ir::Statement::Return(None));
                statements
            }
            Operation::EnterScope(value) => vec![cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Name(scope_cursor_name(value.scope)),
                source: self.scope_entry_cursor(value.scope),
            }],
            Operation::UnitValue(_)
            | Operation::IfDecision(_)
            | Operation::IfLetDecision(_)
            | Operation::MatchDecision(_)
            | Operation::LoopControl(_)
            | Operation::WhileControl(_)
            | Operation::ForControl(_)
            | Operation::BreakControl(_)
            | Operation::ContinueControl(_)
            | Operation::BeginBranch(_)
            | Operation::CompleteBranch(_)
            | Operation::BeginLockEffect(_)
            | Operation::EndLockEffect(_)
            | Operation::EnterUnchecked(_)
            | Operation::ExitUnchecked(_)
            | Operation::CaptureMove(_)
            | Operation::CaptureCopy(_)
            | Operation::CaptureParametric(_)
            | Operation::EnterMoveBlock(_)
            | Operation::AdoptOwnedValue(_)
            | Operation::ReleaseOwnedValue(_) => Vec::new(),
            Operation::ExitScope(value) => self.cleanup(value.exit),
            other => {
                let site = other.site().id;
                let representation = operation_representation(other);
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: site,
                        representation,
                    });
                Vec::new()
            }
        }
    }

    fn operation_at(
        &mut self,
        operation: &Operation,
        moment: ExecutionMomentId,
    ) -> Vec<cpp_ir::Statement> {
        match operation {
            Operation::AddAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::Add,
                moment,
            ),
            Operation::SubtractAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::Subtract,
                moment,
            ),
            Operation::MultiplyAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::Multiply,
                moment,
            ),
            Operation::DivideAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::Divide,
                moment,
            ),
            Operation::RemainderAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::Remainder,
                moment,
            ),
            Operation::BitAndAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::BitAnd,
                moment,
            ),
            Operation::BitOrAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::BitOr,
                moment,
            ),
            Operation::BitXorAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::BitXor,
                moment,
            ),
            Operation::ShiftLeftAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::ShiftLeft,
                moment,
            ),
            Operation::ShiftRightAssign(value) => self.compound_assignment_at(
                value.previous,
                value.computed,
                value.target,
                value.operand,
                &value.phases,
                cpp_ir::BinaryOperator::ShiftRight,
                moment,
            ),
            Operation::Assign(value) => {
                if value.replacement.write_after == moment {
                    self.copy_to_pointer(value.target, value.value)
                } else {
                    Vec::new()
                }
            }
            _ => {
                let produced_at = self
                    .post
                    .values
                    .entries
                    .iter()
                    .filter_map(|value| match value.definition {
                        ValueDefinition::OperationResult {
                            operation: candidate,
                            produced_at,
                        }
                        | ValueDefinition::ConditionalResult {
                            operation: candidate,
                            produced_at,
                            ..
                        } if candidate == operation.site().id => Some(produced_at),
                        _ => None,
                    })
                    .min_by_key(|candidate| candidate.0);
                let emit_at = produced_at.unwrap_or(operation.site().execution_moments.first);
                if emit_at == moment {
                    self.operation(operation)
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn compound_assignment_at(
        &mut self,
        previous: ValueId,
        computed: ValueId,
        target: EvaluatedPlaceId,
        operand: ValueId,
        phases: &ReadModifyWriteMoments,
        operator: cpp_ir::BinaryOperator,
        moment: ExecutionMomentId,
    ) -> Vec<cpp_ir::Statement> {
        if moment == phases.read_previous {
            return self.copy_from_pointer(previous, evaluated_name(target));
        }
        if moment == phases.compute {
            return self.binary(computed, previous, operand, operator);
        }
        if moment == phases.write {
            return self.copy_to_pointer(target, computed);
        }
        Vec::new()
    }

    fn create_pool(&mut self, value: &CreatePool) -> Vec<cpp_ir::Statement> {
        let backing = self.planned.storage.backings.iter().find_map(|backing| {
            if backing.owner != value.result {
                return None;
            }
            match &backing.kind {
                BackingStorageKind::PoolSlots {
                    state_start,
                    slots_start,
                    occupancy_start,
                    free_slots_start,
                    ..
                } => Some((
                    *state_start,
                    *slots_start,
                    *occupancy_start,
                    *free_slots_start,
                )),
                BackingStorageKind::GrowingRegion { .. } => None,
            }
        });
        let Some((state, slots, occupancy, free_slots)) = backing else {
            self.errors
                .push(CppBackendError::MissingOperationRepresentation {
                    operation: value.site.id,
                    representation: "CreatePool without planned backing",
                });
            return Vec::new();
        };
        let element_size = self.fixed_size(value.element);
        vec![expression_call(
            "corbo_pool_init_planned",
            vec![
                reinterpret_pointer(
                    "corbo_pool",
                    cpp_ir::Expression::Name(value_name(value.result)),
                ),
                reinterpret_pointer("corbo_pool_state", self.stack_address(state)),
                reinterpret_pointer("std::uint8_t", self.stack_address(slots)),
                reinterpret_pointer("std::uint8_t", self.stack_address(occupancy)),
                reinterpret_pointer("std::size_t", self.stack_address(free_slots)),
                self.typed_value(value.capacity),
                cpp_ir::Expression::Unsigned(element_size as u128),
                cpp_ir::Expression::Null,
            ],
        )]
    }

    fn native_operation(&mut self, value: &NativeOperation) -> Vec<cpp_ir::Statement> {
        match value.kind {
            NativeOperationKind::Construct { ty } => self.construct_native(value, ty),
            NativeOperationKind::FunctionItem(function) => {
                let layout = self
                    .layouts
                    .get(&self.post.values.entries[value.result.0 as usize].ty)
                    .copied();
                let Some(NativeDescriptorLayout::Callable {
                    function: function_offset,
                    environment,
                }) = layout.and_then(|layout| layout.native.clone())
                else {
                    self.errors
                        .push(CppBackendError::MissingOperationRepresentation {
                            operation: value.site.id,
                            representation: "FunctionItem without callable layout",
                        });
                    return Vec::new();
                };
                vec![
                    expression_call(
                        "corbo_store_pointer",
                        vec![
                            byte_offset(
                                cpp_ir::Expression::Name(value_name(value.result)),
                                function_offset,
                            ),
                            cpp_ir::Expression::ReinterpretCast {
                                ty: cpp_ir::Type::Void.pointer_to(true),
                                value: Box::new(cpp_ir::Expression::Name(function_name(function))),
                            },
                        ],
                    ),
                    expression_call(
                        "corbo_store_pointer",
                        vec![
                            byte_offset(
                                cpp_ir::Expression::Name(value_name(value.result)),
                                environment,
                            ),
                            cpp_ir::Expression::Null,
                        ],
                    ),
                ]
            }
            NativeOperationKind::Primitive(_)
            | NativeOperationKind::RuntimeLaunch { .. }
            | NativeOperationKind::Join { .. }
            | NativeOperationKind::Collection { .. } => {
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: value.site.id,
                        representation: "NativeOperation runtime action",
                    });
                Vec::new()
            }
        }
    }

    fn construct_native(&mut self, value: &NativeOperation, ty: TypeId) -> Vec<cpp_ir::Statement> {
        let destination = cpp_ir::Expression::Name(value_name(value.result));
        match self.post.types.entries[ty.0 as usize].kind {
            TypeDefinition::GrowingSequence { element } => vec![expression_call(
                "corbo_region_init",
                vec![
                    reinterpret_pointer("corbo_region", destination),
                    cpp_ir::Expression::Unsigned(self.fixed_size(element) as u128),
                    self.destructor_callback(element),
                ],
            )],
            TypeDefinition::GrowingString => vec![expression_call(
                "corbo_region_init",
                vec![
                    reinterpret_pointer("corbo_region", destination),
                    cpp_ir::Expression::Unsigned(1),
                    cpp_ir::Expression::Null,
                ],
            )],
            TypeDefinition::KeyedCollection { value: element, .. } => {
                let layout = self.layouts.get(&element).copied();
                let Some(layout) = layout else {
                    self.errors.push(CppBackendError::MissingLayout(element));
                    return Vec::new();
                };
                vec![expression_call(
                    "corbo_map_init",
                    vec![
                        reinterpret_pointer("corbo_map", destination),
                        cpp_ir::Expression::Unsigned(self.fixed_size(element) as u128),
                        cpp_ir::Expression::Unsigned(layout.alignment as u128),
                        self.destructor_callback(element),
                    ],
                )]
            }
            TypeDefinition::InlineUtf8 { .. } => vec![cpp_ir::Statement::ZeroBytes {
                destination,
                bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
            }],
            _ => {
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: value.site.id,
                        representation: "Construct for non-native type",
                    });
                Vec::new()
            }
        }
    }

    fn destructor_callback(&self, ty: TypeId) -> cpp_ir::Expression {
        self.post
            .contracts
            .destructors
            .iter()
            .find(|destructor| destructor.ty == ty)
            .map(|destructor| cpp_ir::Expression::Name(destructor_name(destructor.id)))
            .unwrap_or(cpp_ir::Expression::Null)
    }

    fn stack_address(&mut self, cursor: CursorExpressionId) -> cpp_ir::Expression {
        cpp_ir::Expression::ByteOffset {
            base: Box::new(cpp_ir::Expression::Member {
                base: Box::new(cpp_ir::Expression::Name("corbo_fixed_stack".to_owned())),
                member: "base".to_owned(),
                through_pointer: false,
            }),
            bytes: Box::new(self.cursor_expression(cursor)),
        }
    }

    fn enter_region_classes(&self, moment: ExecutionMomentId) -> Vec<cpp_ir::Statement> {
        self.planned
            .storage
            .region_classes
            .iter()
            .filter(|class| class.entered_at == moment)
            .map(|class| cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Name(region_mark_name(class.id)),
                source: cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name("corbo_region_enter".to_owned())),
                    arguments: vec![
                        cpp_ir::Expression::Unsigned(class.maximum_bytes as u128),
                        cpp_ir::Expression::Unsigned(class.reserved_slots.unwrap_or(0) as u128),
                    ],
                },
            })
            .collect()
    }

    fn cleanup(&mut self, exit: ScopeExitId) -> Vec<cpp_ir::Statement> {
        let Some(plan) = self
            .planned
            .cleanup
            .exits
            .iter()
            .find(|plan| plan.exit == exit)
        else {
            return Vec::new();
        };
        let actions = plan.actions.clone();
        let mut statements = Vec::new();
        for action in actions {
            match action {
                CleanupAction::InvokeUserDestructor { value, function } => {
                    statements.extend(self.call_destructor_hook(value, function));
                }
                CleanupAction::DestroyOwnedComponent {
                    value,
                    position,
                    destructor,
                } => {
                    let ty = self.post.values.entries[value.0 as usize].ty;
                    if matches!(
                        position,
                        PositionSelector::AllElements { .. } | PositionSelector::AllKeys
                    ) {
                        // The planned regional release invokes the runtime
                        // callback for every live owned element.
                        continue;
                    }
                    if position == PositionSelector::AllocationContent {
                        let slot = self
                            .layouts
                            .get(&ty)
                            .and_then(|layout| match layout.native {
                                Some(NativeDescriptorLayout::Allocation { slot, .. }) => Some(slot),
                                _ => None,
                            });
                        if let Some(slot) = slot {
                            statements.push(expression_call(
                                &destructor_name(destructor),
                                vec![cpp_ir::Expression::Call {
                                    callee: Box::new(cpp_ir::Expression::Name(
                                        "corbo_load_pointer".to_owned(),
                                    )),
                                    arguments: vec![byte_offset(
                                        cpp_ir::Expression::Name(value_name(value)),
                                        slot,
                                    )],
                                }],
                            ));
                        } else {
                            self.errors
                                .push(CppBackendError::MissingPositionRepresentation {
                                    ty,
                                    position,
                                });
                        }
                        continue;
                    }
                    if let Some(offset) = self.component_offset(ty, None, &position) {
                        statements.push(expression_call(
                            &destructor_name(destructor),
                            vec![byte_offset(
                                cpp_ir::Expression::Name(value_name(value)),
                                offset,
                            )],
                        ));
                    }
                }
                CleanupAction::ReleaseAllocation { address, .. } => {
                    if let Some(value) = self.value_for_entity(&EntityId::Address(address)) {
                        statements.push(expression_call(
                            "corbo_allocation_drop",
                            vec![reinterpret_pointer(
                                "corbo_allocation",
                                cpp_ir::Expression::Name(value_name(value)),
                            )],
                        ));
                    }
                }
                CleanupAction::RewindCursor { snapshot, .. } => {
                    let cursor = self.planned.storage.snapshots[snapshot.0 as usize].cursor;
                    statements.push(expression_call(
                        "corbo_stack_restore",
                        vec![self.cursor_expression(cursor)],
                    ));
                }
                CleanupAction::ReturnRegion { region, .. } => {
                    statements.extend(self.release_region(region));
                }
                CleanupAction::RestoreRegionClass { class, .. } => {
                    statements.push(expression_call(
                        "corbo_region_restore",
                        vec![cpp_ir::Expression::Name(region_mark_name(class))],
                    ));
                }
            }
        }
        statements
    }

    fn call_destructor_hook(
        &mut self,
        value: ValueId,
        function: FunctionInstanceId,
    ) -> Vec<cpp_ir::Statement> {
        self.call_hook_at(
            cpp_ir::Expression::Name(value_name(value)),
            function,
            format!("drop_arguments_{}_{}", value.0, function.0),
        )
    }

    fn call_hook_at(
        &self,
        value: cpp_ir::Expression,
        function: FunctionInstanceId,
        arguments: String,
    ) -> Vec<cpp_ir::Statement> {
        if self.post.declarations.instances[function.0 as usize]
            .body
            .is_none()
        {
            return Vec::new();
        }
        vec![
            cpp_ir::Statement::Declare {
                ty: cpp_ir::Type::Array {
                    element: Box::new(cpp_ir::Type::Void.pointer_to(true)),
                    length: 1,
                },
                name: arguments.clone(),
                initializer: None,
            },
            cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Index {
                    base: Box::new(cpp_ir::Expression::Name(arguments.clone())),
                    index: Box::new(cpp_ir::Expression::Unsigned(0)),
                },
                source: value,
            },
            expression_call(
                &function_name(function),
                vec![
                    cpp_ir::Expression::Null,
                    cpp_ir::Expression::Name(arguments),
                    cpp_ir::Expression::Null,
                ],
            ),
        ]
    }

    fn release_region(&mut self, region: RegionId) -> Vec<cpp_ir::Statement> {
        let owner = self.planned.storage.backings.iter().find_map(|backing| {
            matches!(backing.kind, BackingStorageKind::GrowingRegion { region: candidate } if candidate == region)
                .then_some(backing.owner)
        });
        let Some(owner) = owner else {
            self.errors.push(CppBackendError::InvalidMemoryPlan(format!(
                "region {:?} has no owning descriptor",
                region
            )));
            return Vec::new();
        };
        let ty = self.post.values.entries[owner.0 as usize].ty;
        let (function, runtime_ty) = match self.post.types.entries[ty.0 as usize].kind {
            TypeDefinition::GrowingSequence { .. } | TypeDefinition::GrowingString => {
                ("corbo_region_drop", "corbo_region")
            }
            TypeDefinition::KeyedCollection { .. } => ("corbo_map_drop", "corbo_map"),
            _ => {
                self.errors.push(CppBackendError::InvalidMemoryPlan(format!(
                    "region {:?} belongs to non-growing value {:?}",
                    region, owner
                )));
                return Vec::new();
            }
        };
        vec![expression_call(
            function,
            vec![reinterpret_pointer(
                runtime_ty,
                cpp_ir::Expression::Name(value_name(owner)),
            )],
        )]
    }

    fn fixed_size(&mut self, ty: TypeId) -> u64 {
        let Some(layout) = self.layouts.get(&ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return 0;
        };
        match layout.size {
            LayoutSize::Fixed(size) => size,
            LayoutSize::FromValue(_) => {
                self.errors.push(CppBackendError::RuntimeSizedLayout(ty));
                0
            }
        }
    }

    fn construct(
        &mut self,
        result: ValueId,
        ty: TypeId,
        variant: Option<VariantId>,
        components: &[ComponentInitialization],
    ) -> Vec<cpp_ir::Statement> {
        let size = self.fixed_size(ty);
        let mut statements = vec![cpp_ir::Statement::ZeroBytes {
            destination: cpp_ir::Expression::Name(value_name(result)),
            bytes: cpp_ir::Expression::Unsigned(size as u128),
        }];
        if let Some(variant) = variant {
            let Some(layout) = self.layouts.get(&ty).copied() else {
                return statements;
            };
            let Some(enumeration) = &layout.variant else {
                self.errors
                    .push(CppBackendError::MissingPositionRepresentation {
                        ty,
                        position: PositionSelector::VariantField {
                            variant,
                            field: FieldId(u32::MAX),
                        },
                    });
                return statements;
            };
            let discriminant = enumeration
                .variants
                .iter()
                .find(|candidate| candidate.variant == variant)
                .map(|candidate| candidate.discriminant)
                .unwrap_or(u64::MAX);
            statements.push(expression_call(
                "corbo_write_discriminant",
                vec![
                    cpp_ir::Expression::Name(value_name(result)),
                    cpp_ir::Expression::Unsigned(enumeration.discriminant_bytes as u128),
                    cpp_ir::Expression::Unsigned(discriminant as u128),
                ],
            ));
        }
        for component in components {
            let Some(offset) = self.component_offset(ty, variant, &component.position) else {
                continue;
            };
            let component_ty = self.post.values.entries[component.value.0 as usize].ty;
            statements.push(cpp_ir::Statement::CopyBytes {
                destination: byte_offset(cpp_ir::Expression::Name(value_name(result)), offset),
                source: cpp_ir::Expression::Name(value_name(component.value)),
                bytes: cpp_ir::Expression::Unsigned(self.fixed_size(component_ty) as u128),
            });
        }
        statements
    }

    fn component_offset(
        &mut self,
        ty: TypeId,
        variant: Option<VariantId>,
        position: &PositionSelector,
    ) -> Option<u64> {
        let Some(layout) = self.layouts.get(&ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return None;
        };
        let offset = match position {
            PositionSelector::Field(field) => layout
                .fields
                .iter()
                .find(|candidate| candidate.field == *field)
                .map(|field| field.byte_offset),
            PositionSelector::TupleElement(position) => layout
                .tuple_elements
                .iter()
                .find(|candidate| candidate.position == *position)
                .map(|element| element.byte_offset),
            PositionSelector::FixedIndex(index) => layout
                .sequence
                .as_ref()
                .map(|sequence| sequence.stride.saturating_mul(*index)),
            PositionSelector::VariantField { variant, field } => {
                layout.variant.as_ref().and_then(|enumeration| {
                    enumeration
                        .variants
                        .iter()
                        .find(|candidate| candidate.variant == *variant)
                        .and_then(|variant| {
                            variant
                                .fields
                                .iter()
                                .find(|candidate| candidate.field == *field)
                        })
                        .map(|field| enumeration.payload_offset + field.byte_offset)
                })
            }
            PositionSelector::State => Some(0),
            PositionSelector::AllocationContent
            | PositionSelector::AllKeys
            | PositionSelector::AllElements { .. }
            | PositionSelector::DynamicIndex(_)
            | PositionSelector::Key(_)
            | PositionSelector::Range { .. }
            | PositionSelector::Symbolic(_) => None,
        }
        .or_else(|| {
            variant.and_then(|variant| {
                if let PositionSelector::Field(field) = position {
                    layout.variant.as_ref().and_then(|enumeration| {
                        enumeration
                            .variants
                            .iter()
                            .find(|candidate| candidate.variant == variant)
                            .and_then(|variant| {
                                variant
                                    .fields
                                    .iter()
                                    .find(|candidate| candidate.field == *field)
                            })
                            .map(|field| enumeration.payload_offset + field.byte_offset)
                    })
                } else {
                    None
                }
            })
        });
        if offset.is_none() {
            self.errors
                .push(CppBackendError::MissingPositionRepresentation {
                    ty,
                    position: position.clone(),
                });
        }
        offset
    }

    fn repeat_array(&mut self, value: &RepeatArray) -> Vec<cpp_ir::Statement> {
        let ty = self.post.values.entries[value.result.0 as usize].ty;
        let Some(sequence) = self
            .layouts
            .get(&ty)
            .and_then(|layout| layout.sequence.clone())
        else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return Vec::new();
        };
        let element_ty = self.post.values.entries[value.seed.0 as usize].ty;
        let mut body = Vec::new();
        body.push(cpp_ir::Statement::CopyBytes {
            destination: cpp_ir::Expression::ByteOffset {
                base: Box::new(cpp_ir::Expression::Name(value_name(value.result))),
                bytes: Box::new(cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Multiply,
                    left: Box::new(cpp_ir::Expression::Name(format!(
                        "repeat_index_{}",
                        value.site.id.0
                    ))),
                    right: Box::new(cpp_ir::Expression::Unsigned(sequence.stride as u128)),
                }),
            },
            source: cpp_ir::Expression::Name(value_name(value.seed)),
            bytes: cpp_ir::Expression::Unsigned(self.fixed_size(element_ty) as u128),
        });
        vec![cpp_ir::Statement::Verbatim(format!(
            "for (std::size_t repeat_index_{} = 0; repeat_index_{} < {}; ++repeat_index_{}) {{\n    std::memcpy(reinterpret_cast<unsigned char*>({}) + repeat_index_{} * {}, {}, {});\n}}",
            value.site.id.0,
            value.site.id.0,
            value.count,
            value.site.id.0,
            value_name(value.result),
            value.site.id.0,
            sequence.stride,
            value_name(value.seed),
            self.fixed_size(element_ty)
        ))]
    }

    fn extract_tuple(&mut self, value: &ExtractTupleField) -> Vec<cpp_ir::Statement> {
        let source_ty = self.post.values.entries[value.source.0 as usize].ty;
        let Some(element) = self
            .layouts
            .get(&source_ty)
            .and_then(|layout| {
                layout
                    .tuple_elements
                    .iter()
                    .find(|element| element.position == value.position)
            })
            .cloned()
        else {
            self.errors
                .push(CppBackendError::MissingPositionRepresentation {
                    ty: source_ty,
                    position: PositionSelector::TupleElement(value.position),
                });
            return Vec::new();
        };
        self.extract_at(
            value.result,
            value.source,
            element.byte_offset,
            value.reference.is_some(),
        )
    }

    fn extract_variant(&mut self, value: &ExtractVariantField) -> Vec<cpp_ir::Statement> {
        let source_ty = self.post.values.entries[value.source.0 as usize].ty;
        let position = PositionSelector::VariantField {
            variant: value.variant,
            field: value.field,
        };
        let Some(offset) = self.component_offset(source_ty, Some(value.variant), &position) else {
            return Vec::new();
        };
        self.extract_at(
            value.result,
            value.source,
            offset,
            value.reference.is_some(),
        )
    }

    fn extract_at(
        &mut self,
        result: ValueId,
        source: ValueId,
        offset: u64,
        reference: bool,
    ) -> Vec<cpp_ir::Statement> {
        let address = byte_offset(cpp_ir::Expression::Name(value_name(source)), offset);
        if reference {
            vec![expression_call(
                "corbo_store_pointer",
                vec![cpp_ir::Expression::Name(value_name(result)), address],
            )]
        } else {
            let ty = self.post.values.entries[result.0 as usize].ty;
            vec![cpp_ir::Statement::CopyBytes {
                destination: cpp_ir::Expression::Name(value_name(result)),
                source: address,
                bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
            }]
        }
    }

    fn call_function(
        &mut self,
        operation: OperationId,
        target: FunctionInstanceId,
        arguments: &[CallArgument],
        result: ValueId,
    ) -> Vec<cpp_ir::Statement> {
        let name = format!("arguments_{}", operation.0);
        let mut statements = vec![cpp_ir::Statement::Declare {
            ty: cpp_ir::Type::Array {
                element: Box::new(cpp_ir::Type::Void.pointer_to(true)),
                length: arguments.len().max(1) as u64,
            },
            name: name.clone(),
            initializer: None,
        }];
        for argument in arguments {
            statements.push(cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Index {
                    base: Box::new(cpp_ir::Expression::Name(name.clone())),
                    index: Box::new(cpp_ir::Expression::Unsigned(
                        argument.parameter_index as u128,
                    )),
                },
                source: cpp_ir::Expression::Name(value_name(argument.value)),
            });
        }
        statements.push(expression_call(
            &function_name(target),
            vec![
                cpp_ir::Expression::Name(value_name(result)),
                cpp_ir::Expression::Name(name),
                cpp_ir::Expression::Null,
            ],
        ));
        statements
    }

    fn create_closure(&mut self, value: &CreateClosure) -> Vec<cpp_ir::Statement> {
        let record = &self.post.contracts.captures[value.captures.0 as usize];
        let Some(layout) = self.layouts.get(&record.ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(record.ty));
            return Vec::new();
        };
        let mut statements = Vec::new();
        for capture in &record.captures {
            let Some(field) = layout
                .fields
                .iter()
                .find(|field| field.field == capture.field)
            else {
                self.errors.push(CppBackendError::MissingFieldLayout {
                    ty: record.ty,
                    field: capture.field,
                });
                continue;
            };
            statements.push(cpp_ir::Statement::CopyBytes {
                destination: byte_offset(
                    cpp_ir::Expression::Name(value_name(value.result)),
                    field.byte_offset,
                ),
                source: cpp_ir::Expression::Name(value_name(capture.value)),
                bytes: cpp_ir::Expression::Unsigned(
                    self.fixed_size(self.post.declarations.fields[capture.field.0 as usize].ty)
                        as u128,
                ),
            });
        }
        statements
    }

    fn adapt_callable(&mut self, value: &AdaptCallable) -> Vec<cpp_ir::Statement> {
        let result_ty = self.post.values.entries[value.result.0 as usize].ty;
        let Some(NativeDescriptorLayout::Callable {
            function,
            environment,
        }) = self
            .layouts
            .get(&result_ty)
            .and_then(|layout| layout.native.clone())
        else {
            self.errors.push(CppBackendError::MissingLayout(result_ty));
            return Vec::new();
        };
        let (source, source_ty) = self.callable_value_address(value.source);
        match self.post.types.entries[source_ty.0 as usize].kind {
            TypeDefinition::Closure { captures, .. } => {
                let record = &self.post.contracts.captures[captures.0 as usize];
                let Some(target) = record.call else {
                    self.errors
                        .push(CppBackendError::MissingOperationRepresentation {
                            operation: value.site.id,
                            representation: "closure without resolved call target",
                        });
                    return Vec::new();
                };
                vec![
                    expression_call(
                        "corbo_store_pointer",
                        vec![
                            byte_offset(
                                cpp_ir::Expression::Name(value_name(value.result)),
                                function,
                            ),
                            cpp_ir::Expression::ReinterpretCast {
                                ty: cpp_ir::Type::Void.pointer_to(true),
                                value: Box::new(cpp_ir::Expression::Name(function_name(target))),
                            },
                        ],
                    ),
                    expression_call(
                        "corbo_store_pointer",
                        vec![
                            byte_offset(
                                cpp_ir::Expression::Name(value_name(value.result)),
                                environment,
                            ),
                            source,
                        ],
                    ),
                ]
            }
            TypeDefinition::Callable(_) => vec![cpp_ir::Statement::CopyBytes {
                destination: cpp_ir::Expression::Name(value_name(value.result)),
                source,
                bytes: cpp_ir::Expression::Unsigned(self.fixed_size(result_ty) as u128),
            }],
            _ => {
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: value.site.id,
                        representation: "AdaptCallable source type",
                    });
                Vec::new()
            }
        }
    }

    fn call_callable(&mut self, value: &CallableCall) -> Vec<cpp_ir::Statement> {
        let arguments_name = format!("arguments_{}", value.site.id.0);
        let mut statements = self.prepare_arguments(&arguments_name, &value.arguments);
        let (source, source_ty) = self.callable_value_address(value.target.callable);
        let (callee, environment) = match self.post.types.entries[source_ty.0 as usize].kind {
            TypeDefinition::Closure { captures, .. } => {
                let record = &self.post.contracts.captures[captures.0 as usize];
                let Some(target) = record.call else {
                    self.errors
                        .push(CppBackendError::MissingOperationRepresentation {
                            operation: value.site.id,
                            representation: "closure without resolved call target",
                        });
                    return statements;
                };
                (cpp_ir::Expression::Name(function_name(target)), source)
            }
            TypeDefinition::Callable(_) => {
                let Some(NativeDescriptorLayout::Callable {
                    function,
                    environment,
                }) = self
                    .layouts
                    .get(&source_ty)
                    .and_then(|layout| layout.native.clone())
                else {
                    self.errors.push(CppBackendError::MissingLayout(source_ty));
                    return statements;
                };
                let function_pointer = cpp_ir::Type::FunctionPointer {
                    result: Box::new(cpp_ir::Type::Void),
                    parameters: vec![
                        cpp_ir::Type::Void.pointer_to(true),
                        cpp_ir::Type::Void.pointer_to(true).pointer_to(true),
                        cpp_ir::Type::Void.pointer_to(true),
                    ],
                };
                (
                    cpp_ir::Expression::ReinterpretCast {
                        ty: function_pointer,
                        value: Box::new(cpp_ir::Expression::Call {
                            callee: Box::new(cpp_ir::Expression::Name(
                                "corbo_load_pointer".to_owned(),
                            )),
                            arguments: vec![byte_offset(source.clone(), function)],
                        }),
                    },
                    cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                        arguments: vec![byte_offset(source, environment)],
                    },
                )
            }
            _ => {
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: value.site.id,
                        representation: "CallableCall target type",
                    });
                return statements;
            }
        };
        statements.push(cpp_ir::Statement::Expression(cpp_ir::Expression::Call {
            callee: Box::new(callee),
            arguments: vec![
                cpp_ir::Expression::Name(value_name(value.result)),
                cpp_ir::Expression::Name(arguments_name),
                environment,
            ],
        }));
        statements
    }

    fn prepare_arguments(&self, name: &str, arguments: &[CallArgument]) -> Vec<cpp_ir::Statement> {
        let mut statements = vec![cpp_ir::Statement::Declare {
            ty: cpp_ir::Type::Array {
                element: Box::new(cpp_ir::Type::Void.pointer_to(true)),
                length: arguments.len().max(1) as u64,
            },
            name: name.to_owned(),
            initializer: None,
        }];
        for argument in arguments {
            statements.push(cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Index {
                    base: Box::new(cpp_ir::Expression::Name(name.to_owned())),
                    index: Box::new(cpp_ir::Expression::Unsigned(
                        argument.parameter_index as u128,
                    )),
                },
                source: cpp_ir::Expression::Name(value_name(argument.value)),
            });
        }
        statements
    }

    fn callable_value_address(&self, value: ValueId) -> (cpp_ir::Expression, TypeId) {
        let ty = self.post.values.entries[value.0 as usize].ty;
        match self.post.types.entries[ty.0 as usize].kind {
            TypeDefinition::Reference { target, .. } => (
                cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                    arguments: vec![cpp_ir::Expression::Name(value_name(value))],
                },
                target,
            ),
            _ => (cpp_ir::Expression::Name(value_name(value)), ty),
        }
    }

    fn copy_value(&mut self, destination: ValueId, source: ValueId) -> Vec<cpp_ir::Statement> {
        self.copy_value_to_expression(cpp_ir::Expression::Name(value_name(destination)), source)
    }

    fn materialize_transfer(
        &mut self,
        destination: ValueId,
        source: ValueId,
    ) -> Vec<cpp_ir::Statement> {
        let aliases_existing_storage = self
            .planned
            .storage
            .values
            .get(destination.0 as usize)
            .is_some_and(|storage| {
                std::iter::once(&storage.alternatives.first)
                    .chain(&storage.alternatives.rest)
                    .all(|alternative| {
                        matches!(
                            alternative.kind,
                            ValueStorageKind::Alias { .. } | ValueStorageKind::SelectAlias { .. }
                        )
                    })
            });
        if aliases_existing_storage {
            return Vec::new();
        }
        let ty = self.post.values.entries[source.0 as usize].ty;
        if self.fixed_size(ty) == 0 {
            return Vec::new();
        }
        vec![cpp_ir::Statement::If {
            condition: cpp_ir::Expression::Binary {
                operator: cpp_ir::BinaryOperator::NotEqual,
                left: Box::new(cpp_ir::Expression::Name(value_name(destination))),
                right: Box::new(cpp_ir::Expression::Name(value_name(source))),
            },
            then_block: cpp_ir::Block {
                statements: vec![cpp_ir::Statement::CopyBytes {
                    destination: cpp_ir::Expression::Name(value_name(destination)),
                    source: cpp_ir::Expression::Name(value_name(source)),
                    bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
                }],
            },
            else_block: None,
        }]
    }

    fn materialize_guarded_transfers(
        &mut self,
        destination: ValueId,
        incoming: &[GuardedValue],
    ) -> Vec<cpp_ir::Statement> {
        let mut statements = Vec::new();
        for incoming in incoming {
            for statement in self.materialize_transfer(destination, incoming.value) {
                statements.push(self.guarded(incoming.guard, statement));
            }
        }
        statements
    }

    fn materialize_parametric_transfer(
        &mut self,
        transfer: &ParametricTransfer,
    ) -> Vec<cpp_ir::Statement> {
        let when_true = self.materialize_transfer(transfer.result, transfer.copied);
        let when_false = self.materialize_transfer(transfer.result, transfer.moved);
        if when_true.is_empty() && when_false.is_empty() {
            return Vec::new();
        }
        vec![cpp_ir::Statement::If {
            condition: self.predicate(transfer.copies),
            then_block: cpp_ir::Block {
                statements: when_true,
            },
            else_block: Some(cpp_ir::Block {
                statements: when_false,
            }),
        }]
    }

    fn copy_value_to_expression(
        &mut self,
        destination: cpp_ir::Expression,
        source: ValueId,
    ) -> Vec<cpp_ir::Statement> {
        let ty = self.post.values.entries[source.0 as usize].ty;
        if self.fixed_size(ty) == 0 {
            return Vec::new();
        }
        vec![cpp_ir::Statement::CopyBytes {
            destination,
            source: cpp_ir::Expression::Name(value_name(source)),
            bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
        }]
    }

    fn copy_from_pointer(
        &mut self,
        destination: ValueId,
        source: String,
    ) -> Vec<cpp_ir::Statement> {
        let ty = self.post.values.entries[destination.0 as usize].ty;
        if self.fixed_size(ty) == 0 {
            return Vec::new();
        }
        vec![cpp_ir::Statement::CopyBytes {
            destination: cpp_ir::Expression::Name(value_name(destination)),
            source: cpp_ir::Expression::Name(source),
            bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
        }]
    }

    fn copy_to_pointer(
        &mut self,
        destination: EvaluatedPlaceId,
        source: ValueId,
    ) -> Vec<cpp_ir::Statement> {
        let ty = self.post.values.entries[source.0 as usize].ty;
        if self.fixed_size(ty) == 0 {
            return Vec::new();
        }
        vec![cpp_ir::Statement::CopyBytes {
            destination: cpp_ir::Expression::Name(evaluated_name(destination)),
            source: cpp_ir::Expression::Name(value_name(source)),
            bytes: cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
        }]
    }

    fn store_reference(
        &mut self,
        destination: ValueId,
        source: EvaluatedPlaceId,
    ) -> Vec<cpp_ir::Statement> {
        vec![expression_call(
            "corbo_store_pointer",
            vec![
                cpp_ir::Expression::Name(value_name(destination)),
                cpp_ir::Expression::Name(evaluated_name(source)),
            ],
        )]
    }

    fn binary(
        &self,
        result: ValueId,
        left: ValueId,
        right: ValueId,
        operator: cpp_ir::BinaryOperator,
    ) -> Vec<cpp_ir::Statement> {
        vec![cpp_ir::Statement::Assign {
            destination: self.typed_value(result),
            source: cpp_ir::Expression::Binary {
                operator,
                left: Box::new(self.typed_value(left)),
                right: Box::new(self.typed_value(right)),
            },
        }]
    }

    fn unary(
        &self,
        result: ValueId,
        operand: ValueId,
        operator: cpp_ir::UnaryOperator,
    ) -> Vec<cpp_ir::Statement> {
        vec![cpp_ir::Statement::Assign {
            destination: self.typed_value(result),
            source: cpp_ir::Expression::Unary {
                operator,
                operand: Box::new(self.typed_value(operand)),
            },
        }]
    }

    fn byte_equality(
        &mut self,
        result: ValueId,
        left: ValueId,
        right: ValueId,
        invert: bool,
    ) -> Vec<cpp_ir::Statement> {
        let ty = self.post.values.entries[left.0 as usize].ty;
        let comparison = cpp_ir::Expression::Binary {
            operator: if invert {
                cpp_ir::BinaryOperator::NotEqual
            } else {
                cpp_ir::BinaryOperator::Equal
            },
            left: Box::new(cpp_ir::Expression::Call {
                callee: Box::new(cpp_ir::Expression::Name("std::memcmp".to_owned())),
                arguments: vec![
                    cpp_ir::Expression::Name(value_name(left)),
                    cpp_ir::Expression::Name(value_name(right)),
                    cpp_ir::Expression::Unsigned(self.fixed_size(ty) as u128),
                ],
            }),
            right: Box::new(cpp_ir::Expression::Signed(0)),
        };
        vec![cpp_ir::Statement::Assign {
            destination: self.typed_value(result),
            source: comparison,
        }]
    }

    fn place_address(&mut self, place: PlaceId) -> Option<cpp_ir::Expression> {
        let place_data = self.post.objects.places[place.0 as usize].clone();
        let (mut address, mut ty) = match place_data.root {
            PlaceRoot::Value(value) => (
                cpp_ir::Expression::Name(value_name(value)),
                self.post.values.entries[value.0 as usize].ty,
            ),
            PlaceRoot::Binding(binding) => (
                cpp_ir::Expression::Name(binding_name(binding)),
                self.post.scopes.bindings[binding.0 as usize].ty,
            ),
            PlaceRoot::Address(address) => {
                let value = self.value_for_entity(&EntityId::Address(address))?;
                (
                    cpp_ir::Expression::Name(value_name(value)),
                    self.post.objects.addresses[address.0 as usize].ty,
                )
            }
            PlaceRoot::Reference(reference) => {
                let value = self.value_for_entity(&EntityId::Reference(reference))?;
                let reference_ty = self.post.objects.references[reference.0 as usize].ty;
                let target = match self.post.types.entries[reference_ty.0 as usize].kind {
                    TypeDefinition::Reference { target, .. } => target,
                    _ => {
                        self.errors
                            .push(CppBackendError::MissingPlaceRepresentation(place));
                        return None;
                    }
                };
                (
                    cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                        arguments: vec![cpp_ir::Expression::Name(value_name(value))],
                    },
                    target,
                )
            }
            PlaceRoot::Collection(collection) => {
                let descriptor = self.post.objects.collections[collection.0 as usize]
                    .descriptor
                    .clone();
                match descriptor {
                    CollectionDescriptor::Address(address) => {
                        let value = self.value_for_entity(&EntityId::Address(address))?;
                        (
                            cpp_ir::Expression::Name(value_name(value)),
                            self.post.objects.collections[collection.0 as usize].ty,
                        )
                    }
                    CollectionDescriptor::Place(place) => {
                        let address = self.place_address(place)?;
                        (
                            address,
                            self.post.objects.collections[collection.0 as usize].ty,
                        )
                    }
                }
            }
        };
        let mut selected_variant = None;
        for projection in place_data.projections {
            match projection {
                PlaceProjection::Dereference | PlaceProjection::AllocationContent => {
                    let pointer_offset = match self.post.types.entries[ty.0 as usize].kind {
                        TypeDefinition::Reference { .. } => 0,
                        TypeDefinition::Allocation { .. } => self
                            .layouts
                            .get(&ty)
                            .and_then(|layout| match layout.native {
                                Some(NativeDescriptorLayout::Allocation { slot, .. }) => Some(slot),
                                _ => None,
                            })
                            .unwrap_or_else(|| {
                                self.errors
                                    .push(CppBackendError::MissingPlaceRepresentation(place));
                                0
                            }),
                        _ => 0,
                    };
                    address = cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                        arguments: vec![byte_offset(address, pointer_offset)],
                    };
                    ty = match self.post.types.entries[ty.0 as usize].kind {
                        TypeDefinition::Reference { target, .. } => target,
                        TypeDefinition::Allocation { content } => content,
                        _ => {
                            self.errors
                                .push(CppBackendError::MissingPlaceRepresentation(place));
                            return None;
                        }
                    };
                }
                PlaceProjection::Field(field) => {
                    let layout = self.layouts.get(&ty).copied()?;
                    let field_layout = if let Some(variant) = selected_variant {
                        layout
                            .variant
                            .as_ref()
                            .and_then(|enumeration| {
                                enumeration
                                    .variants
                                    .iter()
                                    .find(|candidate| candidate.variant == variant)
                            })
                            .and_then(|variant| {
                                variant
                                    .fields
                                    .iter()
                                    .find(|candidate| candidate.field == field)
                            })
                    } else {
                        layout
                            .fields
                            .iter()
                            .find(|candidate| candidate.field == field)
                    };
                    let Some(field_layout) = field_layout else {
                        self.errors
                            .push(CppBackendError::MissingFieldLayout { ty, field });
                        return None;
                    };
                    let offset = layout
                        .variant
                        .as_ref()
                        .filter(|_| selected_variant.is_some())
                        .map(|enumeration| enumeration.payload_offset)
                        .unwrap_or(0)
                        + field_layout.byte_offset;
                    address = cpp_ir::Expression::ByteOffset {
                        base: Box::new(address),
                        bytes: Box::new(cpp_ir::Expression::Unsigned(offset as u128)),
                    };
                    ty = self.planned.layouts.layouts[field_layout.layout.0 as usize].ty;
                    selected_variant = None;
                }
                PlaceProjection::TupleElement(position) => {
                    let Some(element) = self
                        .layouts
                        .get(&ty)
                        .and_then(|layout| {
                            layout
                                .tuple_elements
                                .iter()
                                .find(|element| element.position == position)
                        })
                        .cloned()
                    else {
                        self.errors
                            .push(CppBackendError::MissingPlaceRepresentation(place));
                        return None;
                    };
                    address = cpp_ir::Expression::ByteOffset {
                        base: Box::new(address),
                        bytes: Box::new(cpp_ir::Expression::Unsigned(element.byte_offset as u128)),
                    };
                    ty = self.planned.layouts.layouts[element.layout.0 as usize].ty;
                }
                PlaceProjection::Variant(variant) => selected_variant = Some(variant),
                PlaceProjection::Index(index) => {
                    let (base, element, stride) = self.indexed_storage(address, ty, place)?;
                    address = cpp_ir::Expression::ByteOffset {
                        base: Box::new(base),
                        bytes: Box::new(cpp_ir::Expression::Binary {
                            operator: cpp_ir::BinaryOperator::Multiply,
                            left: Box::new(self.typed_value(index)),
                            right: Box::new(cpp_ir::Expression::Unsigned(stride as u128)),
                        }),
                    };
                    ty = element;
                }
                PlaceProjection::Range { start, .. } => {
                    let (base, element, stride) = self.indexed_storage(address, ty, place)?;
                    address = cpp_ir::Expression::ByteOffset {
                        base: Box::new(base),
                        bytes: Box::new(cpp_ir::Expression::Binary {
                            operator: cpp_ir::BinaryOperator::Multiply,
                            left: Box::new(self.typed_value(start)),
                            right: Box::new(cpp_ir::Expression::Unsigned(stride as u128)),
                        }),
                    };
                    ty = element;
                }
                PlaceProjection::Key(_) => {
                    self.errors
                        .push(CppBackendError::MissingPlaceRepresentation(place));
                    return None;
                }
            }
        }
        Some(address)
    }

    fn value_for_entity(&mut self, entity: &EntityId) -> Option<ValueId> {
        let value = self
            .post
            .objects
            .value_entities
            .iter()
            .find(|identity| &identity.entity == entity)
            .map(|identity| identity.value);
        if value.is_none() {
            self.errors
                .push(CppBackendError::MissingPlaceRepresentation(PlaceId(
                    u32::MAX,
                )));
        }
        value
    }

    fn indexed_storage(
        &mut self,
        address: cpp_ir::Expression,
        ty: TypeId,
        place: PlaceId,
    ) -> Option<(cpp_ir::Expression, TypeId, u64)> {
        let (base, element) = match self.post.types.entries[ty.0 as usize].kind {
            TypeDefinition::Array { element, .. } => (address, element),
            TypeDefinition::Slice { element } | TypeDefinition::GrowingSequence { element } => (
                cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                    arguments: vec![address],
                },
                element,
            ),
            _ => {
                self.errors
                    .push(CppBackendError::MissingPlaceRepresentation(place));
                return None;
            }
        };
        let stride = self.fixed_size(element);
        Some((base, element, stride))
    }

    fn index_place(&mut self, value: &IndexPlace) -> Vec<cpp_ir::Statement> {
        let ResolvedIndexAccess::Contiguous { element } = value.access else {
            self.errors
                .push(CppBackendError::MissingOperationRepresentation {
                    operation: value.site.id,
                    representation: "intrinsic IndexPlace",
                });
            return Vec::new();
        };
        let Some(base) = self.contiguous_data(value.base, element) else {
            return Vec::new();
        };
        let stride = self.fixed_size(element);
        vec![cpp_ir::Statement::Assign {
            destination: cpp_ir::Expression::Name(evaluated_name(value.result)),
            source: cpp_ir::Expression::ByteOffset {
                base: Box::new(base),
                bytes: Box::new(cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Multiply,
                    left: Box::new(self.typed_value(value.index)),
                    right: Box::new(cpp_ir::Expression::Unsigned(stride as u128)),
                }),
            },
        }]
    }

    fn slice_place(&mut self, value: &SlicePlace) -> Vec<cpp_ir::Statement> {
        let Some(base) = self.contiguous_data(value.base, value.element) else {
            return Vec::new();
        };
        let stride = self.fixed_size(value.element);
        vec![cpp_ir::Statement::Assign {
            destination: cpp_ir::Expression::Name(evaluated_name(value.result)),
            source: cpp_ir::Expression::ByteOffset {
                base: Box::new(base),
                bytes: Box::new(cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Multiply,
                    left: Box::new(self.typed_value(value.start)),
                    right: Box::new(cpp_ir::Expression::Unsigned(stride as u128)),
                }),
            },
        }]
    }

    fn slice_view(&mut self, value: &SliceView) -> Vec<cpp_ir::Statement> {
        let ResolvedSliceAccess::Contiguous { element } = value.access else {
            self.errors
                .push(CppBackendError::MissingOperationRepresentation {
                    operation: value.site.id,
                    representation: "intrinsic SliceView",
                });
            return Vec::new();
        };
        let Some(base) = self.contiguous_data(value.base, element) else {
            return Vec::new();
        };
        let ty = self.post.values.entries[value.result.0 as usize].ty;
        let Some(NativeDescriptorLayout::View { pointer, length }) = self
            .layouts
            .get(&ty)
            .and_then(|layout| layout.native.clone())
        else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return Vec::new();
        };
        let stride = self.fixed_size(element);
        let data = cpp_ir::Expression::ByteOffset {
            base: Box::new(base),
            bytes: Box::new(cpp_ir::Expression::Binary {
                operator: cpp_ir::BinaryOperator::Multiply,
                left: Box::new(self.typed_value(value.start)),
                right: Box::new(cpp_ir::Expression::Unsigned(stride as u128)),
            }),
        };
        vec![
            expression_call(
                "corbo_store_pointer",
                vec![
                    byte_offset(cpp_ir::Expression::Name(value_name(value.result)), pointer),
                    data,
                ],
            ),
            cpp_ir::Statement::Assign {
                destination: self.size_at(byte_offset(
                    cpp_ir::Expression::Name(value_name(value.result)),
                    length,
                )),
                source: cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Subtract,
                    left: Box::new(self.typed_value(value.end)),
                    right: Box::new(self.typed_value(value.start)),
                },
            },
        ]
    }

    fn sequence_length(&mut self, value: &SequenceLength) -> Vec<cpp_ir::Statement> {
        let source_ty = self.evaluated_type(value.source);
        let descriptor = cpp_ir::Expression::Name(evaluated_name(value.source));
        let length = match self.post.types.entries[source_ty.0 as usize].kind {
            TypeDefinition::GrowingSequence { .. } | TypeDefinition::GrowingString => {
                let Some(NativeDescriptorLayout::Region { length, .. }) = self
                    .layouts
                    .get(&source_ty)
                    .and_then(|layout| layout.native.clone())
                else {
                    self.errors.push(CppBackendError::MissingLayout(source_ty));
                    return Vec::new();
                };
                self.size_at(byte_offset(descriptor, length))
            }
            TypeDefinition::InlineUtf8 { .. } => {
                let Some(NativeDescriptorLayout::InlineUtf8 { length, .. }) = self
                    .layouts
                    .get(&source_ty)
                    .and_then(|layout| layout.native.clone())
                else {
                    self.errors.push(CppBackendError::MissingLayout(source_ty));
                    return Vec::new();
                };
                self.size_at(byte_offset(descriptor, length))
            }
            TypeDefinition::Slice { .. } | TypeDefinition::StrData => {
                let Some((view, view_ty)) = self.root_descriptor(value.source) else {
                    return Vec::new();
                };
                let Some(NativeDescriptorLayout::View { length, .. }) = self
                    .layouts
                    .get(&view_ty)
                    .and_then(|layout| layout.native.clone())
                else {
                    self.errors.push(CppBackendError::MissingLayout(view_ty));
                    return Vec::new();
                };
                self.size_at(byte_offset(view, length))
            }
            _ => {
                self.errors
                    .push(CppBackendError::MissingOperationRepresentation {
                        operation: value.site.id,
                        representation: "SequenceLength for non-contiguous type",
                    });
                return Vec::new();
            }
        };
        vec![cpp_ir::Statement::Assign {
            destination: self.typed_value(value.result),
            source: length,
        }]
    }

    fn contiguous_data(
        &mut self,
        source: EvaluatedPlaceId,
        _element: TypeId,
    ) -> Option<cpp_ir::Expression> {
        let ty = self.evaluated_type(source);
        let address = cpp_ir::Expression::Name(evaluated_name(source));
        match self.post.types.entries[ty.0 as usize].kind {
            TypeDefinition::Array { .. }
            | TypeDefinition::Slice { .. }
            | TypeDefinition::StrData => Some(address),
            TypeDefinition::GrowingSequence { .. } | TypeDefinition::GrowingString => {
                let data = match self
                    .layouts
                    .get(&ty)
                    .and_then(|layout| layout.native.clone())
                {
                    Some(NativeDescriptorLayout::Region { data, .. }) => data,
                    _ => {
                        self.errors.push(CppBackendError::MissingLayout(ty));
                        return None;
                    }
                };
                Some(cpp_ir::Expression::Call {
                    callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                    arguments: vec![byte_offset(address, data)],
                })
            }
            TypeDefinition::InlineUtf8 { .. } => {
                let data = match self
                    .layouts
                    .get(&ty)
                    .and_then(|layout| layout.native.clone())
                {
                    Some(NativeDescriptorLayout::InlineUtf8 { data, .. }) => data,
                    _ => {
                        self.errors.push(CppBackendError::MissingLayout(ty));
                        return None;
                    }
                };
                Some(byte_offset(address, data))
            }
            _ => {
                self.errors
                    .push(CppBackendError::MissingPlaceRepresentation(
                        self.post.objects.evaluated_places[source.0 as usize].definition,
                    ));
                None
            }
        }
    }

    fn root_descriptor(
        &mut self,
        source: EvaluatedPlaceId,
    ) -> Option<(cpp_ir::Expression, TypeId)> {
        let place_id = self.post.objects.evaluated_places[source.0 as usize].definition;
        let place = &self.post.objects.places[place_id.0 as usize];
        match place.root {
            PlaceRoot::Value(value) => Some((
                cpp_ir::Expression::Name(value_name(value)),
                self.post.values.entries[value.0 as usize].ty,
            )),
            PlaceRoot::Binding(binding) => Some((
                cpp_ir::Expression::Name(binding_name(binding)),
                self.post.scopes.bindings[binding.0 as usize].ty,
            )),
            PlaceRoot::Address(address) => {
                let value = self.value_for_entity(&EntityId::Address(address))?;
                Some((
                    cpp_ir::Expression::Name(value_name(value)),
                    self.post.objects.addresses[address.0 as usize].ty,
                ))
            }
            PlaceRoot::Reference(reference) => {
                let value = self.value_for_entity(&EntityId::Reference(reference))?;
                Some((
                    cpp_ir::Expression::Name(value_name(value)),
                    self.post.objects.references[reference.0 as usize].ty,
                ))
            }
            PlaceRoot::Collection(_) => {
                self.errors
                    .push(CppBackendError::MissingPlaceRepresentation(place_id));
                None
            }
        }
    }

    fn size_at(&self, address: cpp_ir::Expression) -> cpp_ir::Expression {
        cpp_ir::Expression::Unary {
            operator: cpp_ir::UnaryOperator::Dereference,
            operand: Box::new(cpp_ir::Expression::ReinterpretCast {
                ty: cpp_ir::Type::Size.pointer_to(true),
                value: Box::new(address),
            }),
        }
    }

    fn project_field(
        &mut self,
        base: EvaluatedPlaceId,
        field: FieldId,
        result: EvaluatedPlaceId,
    ) -> Vec<cpp_ir::Statement> {
        let base_ty = self.evaluated_type(base);
        let Some(offset) = self.field_offset(base_ty, field) else {
            return Vec::new();
        };
        vec![cpp_ir::Statement::Assign {
            destination: cpp_ir::Expression::Name(evaluated_name(result)),
            source: byte_offset(cpp_ir::Expression::Name(evaluated_name(base)), offset),
        }]
    }

    fn project_tuple(
        &mut self,
        base: EvaluatedPlaceId,
        position: u32,
        result: EvaluatedPlaceId,
    ) -> Vec<cpp_ir::Statement> {
        let base_ty = self.evaluated_type(base);
        let Some(element) = self.layouts.get(&base_ty).and_then(|layout| {
            layout
                .tuple_elements
                .iter()
                .find(|element| element.position == position)
        }) else {
            self.errors
                .push(CppBackendError::MissingPlaceRepresentation(
                    self.post.objects.evaluated_places[base.0 as usize].definition,
                ));
            return Vec::new();
        };
        vec![cpp_ir::Statement::Assign {
            destination: cpp_ir::Expression::Name(evaluated_name(result)),
            source: byte_offset(
                cpp_ir::Expression::Name(evaluated_name(base)),
                element.byte_offset,
            ),
        }]
    }

    fn evaluated_type(&self, evaluated: EvaluatedPlaceId) -> TypeId {
        let place = self.post.objects.evaluated_places[evaluated.0 as usize].definition;
        self.post.objects.places[place.0 as usize].ty
    }

    fn bindings_for_body(&self, body: BodyId) -> Vec<&Binding> {
        self.post
            .scopes
            .bindings
            .iter()
            .filter(|binding| self.scope_belongs_to_body(binding.scope, body))
            .collect()
    }

    fn scopes_for_body(&self, body: BodyId) -> Vec<&Scope> {
        self.post
            .scopes
            .entries
            .iter()
            .filter(|scope| self.scope_belongs_to_body(scope.id, body))
            .collect()
    }

    fn scope_belongs_to_body(&self, mut scope: ScopeId, body: BodyId) -> bool {
        loop {
            match self.post.scopes.entries[scope.0 as usize].context {
                ScopeContext::Body(candidate)
                | ScopeContext::Unreachable {
                    body: candidate, ..
                } => {
                    return candidate == body;
                }
                _ => match self.post.scopes.entries[scope.0 as usize].lexical_parent {
                    Some(parent) => scope = parent,
                    None => return false,
                },
            }
        }
    }

    fn field_offset(&mut self, ty: TypeId, field: FieldId) -> Option<u64> {
        let Some(layout) = self.layouts.get(&ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return None;
        };
        let Some(field_layout) = layout
            .fields
            .iter()
            .find(|candidate| candidate.field == field)
        else {
            self.errors
                .push(CppBackendError::MissingFieldLayout { ty, field });
            return None;
        };
        Some(field_layout.byte_offset)
    }

    fn bind_constant(&mut self, value: &Value) -> Vec<cpp_ir::Statement> {
        let constant = match &value.definition {
            ValueDefinition::Constant(id) => self.post.declarations.constants[id.0 as usize]
                .value
                .clone(),
            ValueDefinition::ConfiguredConstant { value, .. } => value.clone(),
            _ => return Vec::new(),
        };
        let initializer = match constant {
            ConstantValue::Integer(number) => Some(cpp_ir::Expression::Signed(number)),
            ConstantValue::Unsigned(number) => Some(cpp_ir::Expression::Unsigned(number)),
            ConstantValue::Float32(bits) => Some(cpp_ir::Expression::FloatBits {
                bits: bits as u64,
                width: 32,
            }),
            ConstantValue::Float64(bits) => Some(cpp_ir::Expression::FloatBits { bits, width: 64 }),
            ConstantValue::Boolean(value) => Some(cpp_ir::Expression::Boolean(value)),
            ConstantValue::Unit => None,
            ConstantValue::Utf8(_) => {
                self.errors
                    .push(CppBackendError::MissingConstantRepresentation(value.id));
                return Vec::new();
            }
        };
        let local = format!("constant_{}", value.id.0);
        vec![
            cpp_ir::Statement::Declare {
                ty: cpp_ir::Type::Named(type_name(value.ty)),
                name: local.clone(),
                initializer,
            },
            cpp_ir::Statement::Assign {
                destination: cpp_ir::Expression::Name(value_name(value.id)),
                source: cpp_ir::Expression::Unary {
                    operator: cpp_ir::UnaryOperator::AddressOf,
                    operand: Box::new(cpp_ir::Expression::Name(local)),
                },
            },
        ]
    }

    fn cursor_expression(&mut self, id: CursorExpressionId) -> cpp_ir::Expression {
        let expression = self.planned.storage.cursors[id.0 as usize].clone();
        match expression.kind {
            CursorExpressionKind::ScopeUpperLimit(_) => cpp_ir::Expression::Member {
                base: Box::new(cpp_ir::Expression::Name("corbo_fixed_stack".to_owned())),
                member: "capacity".to_owned(),
                through_pointer: false,
            },
            CursorExpressionKind::IncomingScopeCursor(scope) => {
                cpp_ir::Expression::Name(scope_cursor_name(scope))
            }
            CursorExpressionKind::AdvanceByType { base, ty } => {
                let Some(layout) = self.layouts.get(&ty).copied() else {
                    self.errors.push(CppBackendError::MissingLayout(ty));
                    return cpp_ir::Expression::Unsigned(0);
                };
                let LayoutSize::Fixed(size) = layout.size else {
                    self.errors.push(CppBackendError::RuntimeSizedLayout(ty));
                    return cpp_ir::Expression::Unsigned(0);
                };
                cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Add,
                    left: Box::new(cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_align_size".to_owned())),
                        arguments: vec![
                            self.cursor_expression(base),
                            cpp_ir::Expression::Unsigned(layout.alignment as u128),
                        ],
                    }),
                    right: Box::new(cpp_ir::Expression::Unsigned(size as u128)),
                }
            }
            CursorExpressionKind::Align { base, alignment } => cpp_ir::Expression::Call {
                callee: Box::new(cpp_ir::Expression::Name("corbo_align_size".to_owned())),
                arguments: vec![
                    self.cursor_expression(base),
                    cpp_ir::Expression::Unsigned(alignment as u128),
                ],
            },
            CursorExpressionKind::AdvanceFixedBytes { base, bytes } => cpp_ir::Expression::Binary {
                operator: cpp_ir::BinaryOperator::Add,
                left: Box::new(self.cursor_expression(base)),
                right: Box::new(cpp_ir::Expression::Unsigned(bytes as u128)),
            },
            CursorExpressionKind::AdvancePoolSlots {
                base,
                element,
                count,
            } => {
                let Some(layout) = self.layouts.get(&element).copied() else {
                    self.errors.push(CppBackendError::MissingLayout(element));
                    return cpp_ir::Expression::Unsigned(0);
                };
                let LayoutSize::Fixed(size) = layout.size else {
                    self.errors
                        .push(CppBackendError::RuntimeSizedLayout(element));
                    return cpp_ir::Expression::Unsigned(0);
                };
                cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Add,
                    left: Box::new(cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_align_size".to_owned())),
                        arguments: vec![
                            self.cursor_expression(base),
                            cpp_ir::Expression::Unsigned(layout.alignment as u128),
                        ],
                    }),
                    right: Box::new(cpp_ir::Expression::Binary {
                        operator: cpp_ir::BinaryOperator::Multiply,
                        left: Box::new(cpp_ir::Expression::Unsigned(size as u128)),
                        right: Box::new(self.typed_value(count)),
                    }),
                }
            }
            CursorExpressionKind::AdvanceBytes { base, bytes }
            | CursorExpressionKind::Offset { base, bytes } => cpp_ir::Expression::Binary {
                operator: cpp_ir::BinaryOperator::Add,
                left: Box::new(self.cursor_expression(base)),
                right: Box::new(self.typed_value(bytes)),
            },
            CursorExpressionKind::AdvanceScaledBytes { base, count, width } => {
                cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Add,
                    left: Box::new(self.cursor_expression(base)),
                    right: Box::new(cpp_ir::Expression::Binary {
                        operator: cpp_ir::BinaryOperator::Multiply,
                        left: Box::new(self.typed_value(count)),
                        right: Box::new(cpp_ir::Expression::Unsigned(width as u128)),
                    }),
                }
            }
            CursorExpressionKind::Entry(snapshot) => {
                self.cursor_expression(self.planned.storage.snapshots[snapshot.0 as usize].cursor)
            }
            CursorExpressionKind::Merge(guarded) => {
                let mut incoming = std::iter::once(&guarded.first).chain(&guarded.rest).rev();
                let last = incoming.next().expect("NonEmpty cursor merge");
                let mut result = self.cursor_expression(last.cursor);
                for alternative in incoming {
                    result = cpp_ir::Expression::Conditional {
                        condition: Box::new(self.predicate(alternative.guard)),
                        when_true: Box::new(self.cursor_expression(alternative.cursor)),
                        when_false: Box::new(result),
                    };
                }
                result
            }
        }
    }

    fn scope_entry_cursor(&mut self, scope: ScopeId) -> cpp_ir::Expression {
        let Some(entry) = self
            .planned
            .storage
            .scope_entries
            .iter()
            .find(|entry| entry.scope == scope)
        else {
            return cpp_ir::Expression::Unsigned(0);
        };
        let cursor = entry.cursor;
        if matches!(
            self.planned.storage.cursors[cursor.0 as usize].kind,
            CursorExpressionKind::IncomingScopeCursor(candidate) if candidate == scope
        ) && matches!(
            self.post.scopes.entries[scope.0 as usize].entry,
            ScopeEntry::BodyRoot { .. }
        ) {
            cpp_ir::Expression::Member {
                base: Box::new(cpp_ir::Expression::Name("corbo_fixed_stack".to_owned())),
                member: "cursor".to_owned(),
                through_pointer: false,
            }
        } else {
            self.cursor_expression(cursor)
        }
    }

    fn typed_value(&self, value: ValueId) -> cpp_ir::Expression {
        let ty = self.post.values.entries[value.0 as usize].ty;
        cpp_ir::Expression::Unary {
            operator: cpp_ir::UnaryOperator::Dereference,
            operand: Box::new(cpp_ir::Expression::ReinterpretCast {
                ty: cpp_ir::Type::Named(type_name(ty)).pointer_to(true),
                value: Box::new(cpp_ir::Expression::Name(value_name(value))),
            }),
        }
    }

    fn predicate(&mut self, id: PredicateId) -> cpp_ir::Expression {
        let predicate = self.post.execution.predicates[id.0 as usize].kind.clone();
        match predicate {
            PredicateKind::Always => cpp_ir::Expression::Boolean(true),
            PredicateKind::Boolean { value, expected } => {
                let value = self.typed_value(value);
                if expected {
                    value
                } else {
                    cpp_ir::Expression::Unary {
                        operator: cpp_ir::UnaryOperator::LogicalNot,
                        operand: Box::new(value),
                    }
                }
            }
            PredicateKind::All(predicates) => {
                self.combine_predicates(predicates, cpp_ir::BinaryOperator::LogicalAnd, true)
            }
            PredicateKind::Any(predicates) => {
                self.combine_predicates(predicates, cpp_ir::BinaryOperator::LogicalOr, false)
            }
            PredicateKind::Not(predicate) => cpp_ir::Expression::Unary {
                operator: cpp_ir::UnaryOperator::LogicalNot,
                operand: Box::new(self.predicate(predicate)),
            },
            PredicateKind::Variant { value, variant } => self.variant_predicate(value, variant),
            PredicateKind::Pattern { subject, test } => self.pattern_test(subject, &test),
            PredicateKind::TypeCopiesByValue(_)
            | PredicateKind::ValidTextRange { .. }
            | PredicateKind::DestructorVariant { .. }
            | PredicateKind::RuntimeReady { .. }
            | PredicateKind::PollReady { .. } => {
                self.errors
                    .push(CppBackendError::MissingPredicateRepresentation(id));
                cpp_ir::Expression::Boolean(false)
            }
        }
    }

    fn pattern_test(&mut self, value: ValueId, test: &PatternTest) -> cpp_ir::Expression {
        let ty = self.post.values.entries[value.0 as usize].ty;
        self.pattern_at(cpp_ir::Expression::Name(value_name(value)), ty, test, value)
    }

    fn pattern_at(
        &mut self,
        address: cpp_ir::Expression,
        ty: TypeId,
        test: &PatternTest,
        subject: ValueId,
    ) -> cpp_ir::Expression {
        match test {
            PatternTest::Any | PatternTest::Unit => cpp_ir::Expression::Boolean(true),
            PatternTest::Dereference(inner) => {
                let target = match self.post.types.entries[ty.0 as usize].kind {
                    TypeDefinition::Reference { target, .. } => target,
                    TypeDefinition::Allocation { content } => content,
                    _ => {
                        self.errors
                            .push(CppBackendError::MissingPredicateRepresentation(
                                PredicateId(u32::MAX),
                            ));
                        return cpp_ir::Expression::Boolean(false);
                    }
                };
                let pointer_offset = match self
                    .layouts
                    .get(&ty)
                    .and_then(|layout| layout.native.clone())
                {
                    Some(NativeDescriptorLayout::Allocation { slot, .. }) => slot,
                    _ => 0,
                };
                self.pattern_at(
                    cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name("corbo_load_pointer".to_owned())),
                        arguments: vec![byte_offset(address, pointer_offset)],
                    },
                    target,
                    inner,
                    subject,
                )
            }
            PatternTest::Tuple(parts) => {
                let Some(layout) = self.layouts.get(&ty).copied() else {
                    self.errors.push(CppBackendError::MissingLayout(ty));
                    return cpp_ir::Expression::Boolean(false);
                };
                let elements = layout.tuple_elements.clone();
                let expressions = parts
                    .iter()
                    .enumerate()
                    .filter_map(|(position, part)| {
                        let element = elements
                            .iter()
                            .find(|element| element.position == position as u32)?;
                        let element_ty = self.planned.layouts.layouts[element.layout.0 as usize].ty;
                        Some(self.pattern_at(
                            byte_offset(address.clone(), element.byte_offset),
                            element_ty,
                            part,
                            subject,
                        ))
                    })
                    .collect();
                combine_expressions(expressions, cpp_ir::BinaryOperator::LogicalAnd, true)
            }
            PatternTest::Variant { variant, fields } => {
                let Some(layout) = self.layouts.get(&ty).copied() else {
                    self.errors.push(CppBackendError::MissingLayout(ty));
                    return cpp_ir::Expression::Boolean(false);
                };
                let Some(enumeration) = layout.variant.clone() else {
                    self.errors
                        .push(CppBackendError::MissingPredicateRepresentation(
                            PredicateId(u32::MAX),
                        ));
                    return cpp_ir::Expression::Boolean(false);
                };
                let Some(variant_layout) = enumeration
                    .variants
                    .iter()
                    .find(|candidate| candidate.variant == *variant)
                    .cloned()
                else {
                    self.errors
                        .push(CppBackendError::MissingPredicateRepresentation(
                            PredicateId(u32::MAX),
                        ));
                    return cpp_ir::Expression::Boolean(false);
                };
                let mut expressions = vec![cpp_ir::Expression::Binary {
                    operator: cpp_ir::BinaryOperator::Equal,
                    left: Box::new(cpp_ir::Expression::Call {
                        callee: Box::new(cpp_ir::Expression::Name(
                            "corbo_read_discriminant".to_owned(),
                        )),
                        arguments: vec![
                            address.clone(),
                            cpp_ir::Expression::Unsigned(enumeration.discriminant_bytes as u128),
                        ],
                    }),
                    right: Box::new(cpp_ir::Expression::Unsigned(
                        variant_layout.discriminant as u128,
                    )),
                }];
                for (field, test) in fields {
                    let Some(field_layout) = variant_layout
                        .fields
                        .iter()
                        .find(|candidate| candidate.field == *field)
                    else {
                        self.errors
                            .push(CppBackendError::MissingFieldLayout { ty, field: *field });
                        continue;
                    };
                    expressions.push(self.pattern_at(
                        byte_offset(
                            address.clone(),
                            enumeration.payload_offset + field_layout.byte_offset,
                        ),
                        self.planned.layouts.layouts[field_layout.layout.0 as usize].ty,
                        test,
                        subject,
                    ));
                }
                combine_expressions(expressions, cpp_ir::BinaryOperator::LogicalAnd, true)
            }
        }
    }

    fn combine_predicates(
        &mut self,
        predicates: Vec<PredicateId>,
        operator: cpp_ir::BinaryOperator,
        empty: bool,
    ) -> cpp_ir::Expression {
        predicates
            .into_iter()
            .map(|predicate| self.predicate(predicate))
            .reduce(|left, right| cpp_ir::Expression::Binary {
                operator,
                left: Box::new(left),
                right: Box::new(right),
            })
            .unwrap_or(cpp_ir::Expression::Boolean(empty))
    }

    fn variant_predicate(&mut self, value: ValueId, variant: VariantId) -> cpp_ir::Expression {
        let ty = self.post.values.entries[value.0 as usize].ty;
        let Some(layout) = self.layouts.get(&ty).copied() else {
            self.errors.push(CppBackendError::MissingLayout(ty));
            return cpp_ir::Expression::Boolean(false);
        };
        let Some(enumeration) = &layout.variant else {
            self.errors
                .push(CppBackendError::MissingPredicateRepresentation(
                    PredicateId(0),
                ));
            return cpp_ir::Expression::Boolean(false);
        };
        let discriminant = enumeration
            .variants
            .iter()
            .find(|candidate| candidate.variant == variant)
            .map(|candidate| candidate.discriminant)
            .unwrap_or(u64::MAX);
        cpp_ir::Expression::Binary {
            operator: cpp_ir::BinaryOperator::Equal,
            left: Box::new(cpp_ir::Expression::Call {
                callee: Box::new(cpp_ir::Expression::Name(
                    "corbo_read_discriminant".to_owned(),
                )),
                arguments: vec![
                    cpp_ir::Expression::Name(value_name(value)),
                    cpp_ir::Expression::Unsigned(enumeration.discriminant_bytes as u128),
                ],
            }),
            right: Box::new(cpp_ir::Expression::Unsigned(discriminant as u128)),
        }
    }

    fn route(&mut self, moment: &ExecutionMoment) -> Vec<cpp_ir::Statement> {
        let mut statements = Vec::new();
        for edge in &self.post.execution.edges {
            match edge {
                ExecutionEdge::Sequence(edge) if edge.before == moment.id => {
                    statements.extend(self.route_to(edge.before, edge.after));
                }
                ExecutionEdge::Conditional(edge) if edge.from == moment.id => {
                    let mut routed = self.route_to(edge.from, edge.to);
                    statements.push(cpp_ir::Statement::If {
                        condition: self.predicate(edge.guard),
                        then_block: cpp_ir::Block {
                            statements: std::mem::take(&mut routed),
                        },
                        else_block: None,
                    });
                }
                ExecutionEdge::LoopBack(edge) if edge.from == moment.id => {
                    statements.extend(self.route_to(edge.from, edge.to));
                }
                ExecutionEdge::Resume(edge) if edge.to == moment.id => {}
                ExecutionEdge::PollRetry { from, poll, .. } if *from == moment.id => {
                    statements.push(cpp_ir::Statement::Goto(moment_label(*poll)));
                }
                ExecutionEdge::Call(_)
                | ExecutionEdge::Return(_)
                | ExecutionEdge::Suspend(_)
                | ExecutionEdge::AwaitBody { .. }
                | ExecutionEdge::Sequence(_)
                | ExecutionEdge::Conditional(_)
                | ExecutionEdge::LoopBack(_)
                | ExecutionEdge::Resume(_)
                | ExecutionEdge::PollRetry { .. } => {}
            }
        }
        statements
    }

    fn route_to(
        &mut self,
        from: ExecutionMomentId,
        to: ExecutionMomentId,
    ) -> Vec<cpp_ir::Statement> {
        let transfers = self
            .planned
            .storage
            .edge_transfers
            .iter()
            .filter(|transfer| transfer.from == from && transfer.to == to)
            .cloned()
            .collect::<Vec<_>>();
        let mut statements = Vec::new();
        for counter in &self.planned.storage.iteration_counters {
            if counter
                .entry_edges
                .iter()
                .any(|edge| edge.from == from && edge.to == to)
            {
                statements.push(cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(iteration_name(counter.coordinate)),
                    source: cpp_ir::Expression::Unsigned(0),
                });
            }
            if counter
                .back_edges
                .iter()
                .any(|edge| edge.from == from && edge.to == to)
            {
                statements.push(cpp_ir::Statement::Assign {
                    destination: cpp_ir::Expression::Name(iteration_name(counter.coordinate)),
                    source: cpp_ir::Expression::Binary {
                        operator: cpp_ir::BinaryOperator::Add,
                        left: Box::new(cpp_ir::Expression::Name(iteration_name(
                            counter.coordinate,
                        ))),
                        right: Box::new(cpp_ir::Expression::Unsigned(1)),
                    },
                });
            }
        }
        for transfer in transfers {
            for statement in self.materialize_transfer(transfer.destination, transfer.source) {
                statements.push(self.guarded(transfer.guard, statement));
            }
        }
        statements.push(cpp_ir::Statement::Goto(moment_label(to)));
        statements
    }

    fn entry_definition(&mut self, entry: FunctionInstanceId) -> Option<cpp_ir::Function> {
        let instance = &self.post.declarations.instances[entry.0 as usize];
        if instance.body.is_none() {
            self.errors
                .push(CppBackendError::MissingFunctionBody(entry));
            return None;
        }
        let signature = &self.post.declarations.signatures[instance.signature.0 as usize];
        let result_size = match self
            .layouts
            .get(&signature.result)
            .map(|layout| &layout.size)
        {
            Some(LayoutSize::Fixed(size)) => (*size).max(1),
            _ => {
                self.errors
                    .push(CppBackendError::MissingResultLayout(entry));
                return None;
            }
        };
        let fixed = self.stack_budget(DataStackKind::FixedValues);
        let regions = self.stack_budget(DataStackKind::GrowingRegions);
        Some(cpp_ir::Function {
            linkage: cpp_ir::Linkage::External,
            result: cpp_ir::Type::Signed { bits: 32 },
            name: "main".to_owned(),
            parameters: Vec::new(),
            body: Some(cpp_ir::Block {
                statements: vec![
                    expression_call(
                        "corbo_stack_open",
                        vec![cpp_ir::Expression::Unsigned(fixed as u128)],
                    ),
                    expression_call(
                        "corbo_regions_configure",
                        vec![
                            cpp_ir::Expression::Unsigned(regions as u128),
                            cpp_ir::Expression::Unsigned(self.region_size() as u128),
                        ],
                    ),
                    cpp_ir::Statement::Declare {
                        ty: cpp_ir::Type::Array {
                            element: Box::new(cpp_ir::Type::Char),
                            length: result_size,
                        },
                        name: "result".to_owned(),
                        initializer: None,
                    },
                    expression_call(
                        &format!("corbo_generated::{}", function_name(entry)),
                        vec![
                            cpp_ir::Expression::Name("result".to_owned()),
                            cpp_ir::Expression::Null,
                            cpp_ir::Expression::Null,
                        ],
                    ),
                    expression_call("corbo_regions_close", Vec::new()),
                    expression_call("corbo_stack_close", Vec::new()),
                    cpp_ir::Statement::Return(Some(cpp_ir::Expression::Signed(0))),
                ],
            }),
        })
    }

    fn stack_budget(&self, kind: DataStackKind) -> u64 {
        self.planned
            .storage
            .stacks
            .iter()
            .find(|stack| std::mem::discriminant(&stack.kind) == std::mem::discriminant(&kind))
            .map(|stack| match stack.capacity {
                MemoryBudget::Explicit(bytes) | MemoryBudget::Inferred(bytes) => bytes,
                MemoryBudget::PlatformDefault => 0,
            })
            .unwrap_or(0)
    }

    fn region_size(&self) -> u64 {
        self.planned
            .storage
            .regions
            .iter()
            .filter_map(|region| match region.size {
                MemoryBudget::Explicit(bytes) | MemoryBudget::Inferred(bytes) => Some(bytes),
                MemoryBudget::PlatformDefault => None,
            })
            .max()
            .unwrap_or(0)
    }
}

fn function_shell(instance: FunctionInstanceId, body: Option<cpp_ir::Block>) -> cpp_ir::Function {
    cpp_ir::Function {
        linkage: cpp_ir::Linkage::Internal,
        result: cpp_ir::Type::Void,
        name: function_name(instance),
        parameters: vec![
            cpp_ir::Parameter {
                ty: cpp_ir::Type::Void.pointer_to(true),
                name: "output".to_owned(),
            },
            cpp_ir::Parameter {
                ty: cpp_ir::Type::Void.pointer_to(true).pointer_to(true),
                name: "arguments".to_owned(),
            },
            cpp_ir::Parameter {
                ty: cpp_ir::Type::Void.pointer_to(true),
                name: "environment".to_owned(),
            },
        ],
        body,
    }
}

fn expression_call(name: &str, arguments: Vec<cpp_ir::Expression>) -> cpp_ir::Statement {
    cpp_ir::Statement::Expression(cpp_ir::Expression::Call {
        callee: Box::new(cpp_ir::Expression::Name(name.to_owned())),
        arguments,
    })
}

fn numeric_type(number: NumericType) -> cpp_ir::Type {
    match number {
        NumericType::I32 => cpp_ir::Type::Signed { bits: 32 },
        NumericType::I64 => cpp_ir::Type::Signed { bits: 64 },
        NumericType::U8 => cpp_ir::Type::Unsigned { bits: 8 },
        NumericType::U16 => cpp_ir::Type::Unsigned { bits: 16 },
        NumericType::U32 => cpp_ir::Type::Unsigned { bits: 32 },
        NumericType::U64 => cpp_ir::Type::Unsigned { bits: 64 },
        NumericType::Usize => cpp_ir::Type::Size,
        NumericType::F32 => cpp_ir::Type::Float { bits: 32 },
        NumericType::F64 => cpp_ir::Type::Float { bits: 64 },
    }
}

fn type_name(ty: TypeId) -> String {
    format!("corbo_type_{}", ty.0)
}
fn value_name(value: ValueId) -> String {
    format!("value_{}", value.0)
}
fn binding_name(binding: BindingId) -> String {
    format!("binding_{}", binding.0)
}
fn evaluated_name(place: EvaluatedPlaceId) -> String {
    format!("evaluated_{}", place.0)
}
fn scope_cursor_name(scope: ScopeId) -> String {
    format!("scope_cursor_{}", scope.0)
}
fn moment_label(moment: ExecutionMomentId) -> String {
    format!("moment_{}", moment.0)
}

fn iteration_name(iteration: IterationVariableId) -> String {
    format!("iteration_{}", iteration.0)
}
fn function_name(function: FunctionInstanceId) -> String {
    format!("corbo_function_{}", function.0)
}
fn destructor_name(destructor: DestructorId) -> String {
    format!("corbo_destructor_{}", destructor.0)
}
fn region_mark_name(class: RegionClassId) -> String {
    format!("region_mark_{}", class.0)
}

fn byte_offset(base: cpp_ir::Expression, bytes: u64) -> cpp_ir::Expression {
    cpp_ir::Expression::ByteOffset {
        base: Box::new(base),
        bytes: Box::new(cpp_ir::Expression::Unsigned(bytes as u128)),
    }
}

fn reinterpret_pointer(name: &str, value: cpp_ir::Expression) -> cpp_ir::Expression {
    cpp_ir::Expression::ReinterpretCast {
        ty: cpp_ir::Type::Named(name.to_owned()).pointer_to(true),
        value: Box::new(value),
    }
}

fn combine_expressions(
    expressions: Vec<cpp_ir::Expression>,
    operator: cpp_ir::BinaryOperator,
    empty: bool,
) -> cpp_ir::Expression {
    expressions
        .into_iter()
        .reduce(|left, right| cpp_ir::Expression::Binary {
            operator,
            left: Box::new(left),
            right: Box::new(right),
        })
        .unwrap_or(cpp_ir::Expression::Boolean(empty))
}

/// One arm per semantic operation makes PostAST/codegen coverage inspectable.
fn operation_representation(operation: &Operation) -> &'static str {
    match operation {
        Operation::CreatePool(_) => "CreatePool",
        Operation::NativeOperation(_) => "NativeOperation",
        Operation::EnterScope(_) => "EnterScope",
        Operation::ExitScope(_) => "ExitScope",
        Operation::EvaluatePlace(_) => "EvaluatePlace",
        Operation::ReadValue(_) => "ReadValue",
        Operation::InitializeBinding(_) => "InitializeBinding",
        Operation::InitializeDefault(_) => "InitializeDefault",
        Operation::ReceiveValue(_) => "ReceiveValue",
        Operation::ForwardResult(_) => "ForwardResult",
        Operation::DiscardResult(_) => "DiscardResult",
        Operation::MoveValue(_) => "MoveValue",
        Operation::ParametricTransfer(_) => "ParametricTransfer",
        Operation::CopyPrimitive(_) => "CopyPrimitive",
        Operation::CopyEligibleEnum(_) => "CopyEligibleEnum",
        Operation::BorrowShared(_) => "BorrowShared",
        Operation::BorrowMutable(_) => "BorrowMutable",
        Operation::ReborrowShared(_) => "ReborrowShared",
        Operation::ReborrowMutable(_) => "ReborrowMutable",
        Operation::Assign(_) => "Assign",
        Operation::AddAssign(_) => "AddAssign",
        Operation::SubtractAssign(_) => "SubtractAssign",
        Operation::MultiplyAssign(_) => "MultiplyAssign",
        Operation::DivideAssign(_) => "DivideAssign",
        Operation::RemainderAssign(_) => "RemainderAssign",
        Operation::BitAndAssign(_) => "BitAndAssign",
        Operation::BitOrAssign(_) => "BitOrAssign",
        Operation::BitXorAssign(_) => "BitXorAssign",
        Operation::ShiftLeftAssign(_) => "ShiftLeftAssign",
        Operation::ShiftRightAssign(_) => "ShiftRightAssign",
        Operation::Add(_) => "Add",
        Operation::Subtract(_) => "Subtract",
        Operation::Multiply(_) => "Multiply",
        Operation::Divide(_) => "Divide",
        Operation::Remainder(_) => "Remainder",
        Operation::BitAnd(_) => "BitAnd",
        Operation::BitOr(_) => "BitOr",
        Operation::BitXor(_) => "BitXor",
        Operation::ShiftLeft(_) => "ShiftLeft",
        Operation::ShiftRight(_) => "ShiftRight",
        Operation::Equal(_) => "Equal",
        Operation::NotEqual(_) => "NotEqual",
        Operation::Less(_) => "Less",
        Operation::LessEqual(_) => "LessEqual",
        Operation::Greater(_) => "Greater",
        Operation::GreaterEqual(_) => "GreaterEqual",
        Operation::Negate(_) => "Negate",
        Operation::BooleanNot(_) => "BooleanNot",
        Operation::BitNot(_) => "BitNot",
        Operation::LoopParameter(_) => "LoopParameter",
        Operation::ShortCircuitAnd(_) => "ShortCircuitAnd",
        Operation::ShortCircuitOr(_) => "ShortCircuitOr",
        Operation::IntegerLiteral(_) => "IntegerLiteral",
        Operation::FloatLiteral(_) => "FloatLiteral",
        Operation::BooleanLiteral(_) => "BooleanLiteral",
        Operation::TextLiteral(_) => "TextLiteral",
        Operation::UnitValue(_) => "UnitValue",
        Operation::NumericCast(_) => "NumericCast",
        Operation::DirectCall(_) => "DirectCall",
        Operation::MethodCall(_) => "MethodCall",
        Operation::ExternalCall(_) => "ExternalCall",
        Operation::IntrinsicCall(_) => "IntrinsicCall",
        Operation::CallableCall(_) => "CallableCall",
        Operation::ConstructStruct(_) => "ConstructStruct",
        Operation::ConstructEnum(_) => "ConstructEnum",
        Operation::ConstructTuple(_) => "ConstructTuple",
        Operation::ConstructArray(_) => "ConstructArray",
        Operation::RepeatArray(_) => "RepeatArray",
        Operation::ExtractTupleField(_) => "ExtractTupleField",
        Operation::ExtractVariantField(_) => "ExtractVariantField",
        Operation::ProjectField(_) => "ProjectField",
        Operation::ProjectTupleField(_) => "ProjectTupleField",
        Operation::Dereference(_) => "Dereference",
        Operation::IndexPlace(_) => "IndexPlace",
        Operation::SequenceLength(_) => "SequenceLength",
        Operation::SlicePlace(_) => "SlicePlace",
        Operation::SliceView(_) => "SliceView",
        Operation::TryTextSlice(_) => "TryTextSlice",
        Operation::IfDecision(_) => "IfDecision",
        Operation::IfLetDecision(_) => "IfLetDecision",
        Operation::MatchDecision(_) => "MatchDecision",
        Operation::MergeValue(_) => "MergeValue",
        Operation::LoopControl(_) => "LoopControl",
        Operation::WhileControl(_) => "WhileControl",
        Operation::ForControl(_) => "ForControl",
        Operation::IterationIndex(_) => "IterationIndex",
        Operation::PatternMatches(_) => "PatternMatches",
        Operation::BreakControl(_) => "BreakControl",
        Operation::ContinueControl(_) => "ContinueControl",
        Operation::ReturnControl(_) => "ReturnControl",
        Operation::PropagateResult(_) => "PropagateResult",
        Operation::PropagateOption(_) => "PropagateOption",
        Operation::UnwrapResult(_) => "UnwrapResult",
        Operation::UnwrapOption(_) => "UnwrapOption",
        Operation::CreateClosure(_) => "CreateClosure",
        Operation::AdaptCallable(_) => "AdaptCallable",
        Operation::CreateFuture(_) => "CreateFuture",
        Operation::CreateContractFuture(_) => "CreateContractFuture",
        Operation::CaptureMove(_) => "CaptureMove",
        Operation::CaptureCopy(_) => "CaptureCopy",
        Operation::CaptureParametric(_) => "CaptureParametric",
        Operation::EnterMoveBlock(_) => "EnterMoveBlock",
        Operation::AwaitValue(_) => "AwaitValue",
        Operation::YieldExecution(_) => "YieldExecution",
        Operation::BeginBranch(_) => "BeginBranch",
        Operation::CompleteBranch(_) => "CompleteBranch",
        Operation::BeginLockEffect(_) => "BeginLockEffect",
        Operation::EndLockEffect(_) => "EndLockEffect",
        Operation::DropValue(_) => "DropValue",
        Operation::AdoptOwnedValue(_) => "AdoptOwnedValue",
        Operation::ReleaseOwnedValue(_) => "ReleaseOwnedValue",
        Operation::AllocatePoolSlot(_) => "AllocatePoolSlot",
        Operation::TryAllocatePoolSlot(_) => "TryAllocatePoolSlot",
        Operation::CreateGrowingStorage(_) => "CreateGrowingStorage",
        Operation::GrowStorage(_) => "GrowStorage",
        Operation::EnterUnchecked(_) => "EnterUnchecked",
        Operation::ExitUnchecked(_) => "ExitUnchecked",
        Operation::AddressOf(_) => "AddressOf",
        Operation::ForeignC(_) => "ForeignC",
        Operation::ForeignCpp(_) => "ForeignCpp",
        Operation::ForeignAssembly(_) => "ForeignAssembly",
        Operation::RuntimeCheckOperation(_) => "RuntimeCheckOperation",
    }
}
