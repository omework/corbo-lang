use super::*;

impl Pass {
    fn reserved_layout_property(&mut self, name: &ast::Identifier) -> bool {
        if ast::LayoutProperty::from_name(&name.text).is_none() {
            return false;
        }
        self.errors.push(ResolutionError {
            node_id: id(name),
            span: name.span,
            kind: ResolutionErrorKind::ReservedTypeProperty {
                name: name.text.clone(),
            },
        });
        true
    }

    pub(super) fn register_type(
        &mut self,
        node: &dyn Component,
        name: &ast::Identifier,
        kind: SymbolKind,
        scope: ScopeId,
    ) -> Option<SymbolId> {
        if let Some(&symbol) = self.type_symbols.get(&id(node)) {
            return symbol;
        }
        let symbol = self.register(name, &name.text, kind, id(node), scope);
        self.type_symbols.insert(id(node), symbol);
        symbol
    }

    fn type_scopes(&mut self, symbol: Option<SymbolId>, parent: ScopeId) -> (ScopeId, ScopeId) {
        // Methods can see the type's generic context and outer lexical names,
        // but fields/variants/methods are accessed through their member namespace.
        let context = self.new_scope(parent);
        let members = self.new_scope(context);
        if let Some(symbol) = symbol {
            self.symbols.attach_member_scope(symbol, members);
        }
        (context, members)
    }

    pub(super) fn prepare_extension(
        &mut self,
        extension: &ast::PrimitiveExtension,
        scope: ScopeId,
    ) {
        // Only the package graph can identify std. A module spelling alone
        // (including a manually added module named std) confers no privilege.
        if !self
            .std_package
            .is_some_and(|std| self.module_packages.get(&self.current_module) == Some(&std))
        {
            self.errors.push(ResolutionError {
                node_id: id(extension),
                span: extension.span,
                kind: ResolutionErrorKind::ExtensionOutsideStd,
            });
            return;
        }
        for target in &extension.targets {
            let kind = target.ty.kind;
            let owner = if let Some(owner) = self.symbols.primitive(kind) {
                owner
            } else {
                // Keep the namespace out of lexical lookup. An identifier with
                // the same spelling is still an ordinary variable.
                let namespace = self.new_scope(scope);
                let name = format!("{kind:?}").to_ascii_lowercase();
                let Some(owner) = self.register(
                    target,
                    &name,
                    SymbolKind::Primitive(kind),
                    id(target),
                    namespace,
                ) else {
                    continue;
                };
                let members = self.new_scope(namespace);
                self.symbols.attach_member_scope(owner, members);
                self.symbols.primitives.insert(kind, owner);
                owner
            };
            let members = self.symbols.symbol(owner).unwrap().member_scope.unwrap();
            for method in &target.methods {
                let name = &method.header.name;
                if method.is_system || name.text == "clean" {
                    self.errors.push(ResolutionError {
                        node_id: id(name),
                        span: name.span,
                        kind: ResolutionErrorKind::InvalidPrimitiveMethod {
                            name: name.text.clone(),
                        },
                    });
                } else if !self.reserved_layout_property(name) {
                    self.declare(name, SymbolKind::Method, id(method), members);
                }
            }
        }
    }

    pub(super) fn extension(&mut self, extension: &ast::PrimitiveExtension, scope: ScopeId) {
        for target in &extension.targets {
            self.mark(target, scope);
            self.mark(&target.ty, scope);
            let Some(owner) = self.symbols.primitive(target.ty.kind) else {
                continue;
            };
            let members = self.symbols.symbol(owner).unwrap().member_scope.unwrap();
            let previous = self.current_type.replace(owner);
            // Methods share lookup by receiver, but their lexical context and
            // private access always come from their own declaration module.
            for method in &target.methods {
                self.method(method, members, scope);
            }
            self.current_type = previous;
        }
    }

    pub(super) fn prepare_structure(
        &mut self,
        structure: &ast::StructDefinition,
        scope: ScopeId,
    ) -> (ScopeId, ScopeId) {
        if let Some(&scopes) = self.type_contexts.get(&id(structure)) {
            return scopes;
        }
        let symbol = self.register_type(structure, &structure.name, SymbolKind::Struct, scope);
        self.mark_only(&structure.name, scope);
        let (context, members) = self.type_scopes(symbol, scope);
        for alias in structure.storage_aliases.iter().filter(|a| a.text == "new") {
            self.node_visibility
                .insert(id(alias), ast::Visibility::Public);
            self.declare(alias, SymbolKind::Constructor, id(alias), members);
        }
        for member in &structure.members {
            match member {
                ast::StructMember::Field(field) => {
                    self.declare(&field.name, SymbolKind::Field, id(field), members)
                }
                ast::StructMember::Constructor(constructor) => self.declare(
                    &constructor.name,
                    SymbolKind::Constructor,
                    id(constructor),
                    members,
                ),
                ast::StructMember::Method(method) => {
                    self.declare(&method.header.name, SymbolKind::Method, id(method), members)
                }
                ast::StructMember::Constant(constant) => {
                    if !self.reserved_layout_property(&constant.header.name) {
                        self.declare(
                            &constant.header.name,
                            SymbolKind::Constant,
                            id(constant),
                            members,
                        );
                    }
                }
            }
        }
        self.type_contexts.insert(id(structure), (context, members));
        (context, members)
    }

    pub(super) fn structure(&mut self, structure: &ast::StructDefinition, scope: ScopeId) {
        let (context, members) = self.prepare_structure(structure, scope);
        let owner = self.current_type;
        self.current_type = self.type_symbols[&id(structure)];
        let generics = self.annotations(&structure.annotations, context);
        self.owner_generics(&structure.name, id(structure), scope, generics);
        if let Some(ty) = &structure.storage_type {
            self.visit(ty.as_component(), context);
        }
        if let Some(field) = &structure.storage_field {
            self.mark_only(field, members);
            self.usage(field, &field.text, members);
        }
        for alias in &structure.storage_aliases {
            self.mark_only(alias, members);
        }
        if let Some(qualifier) = &structure.read {
            self.visit(qualifier, context);
        }
        if let Some(qualifier) = &structure.scoped {
            self.visit(qualifier, context);
        }
        if let Some(qualifier) = &structure.not_send {
            self.visit(qualifier, context);
        }
        for member in &structure.members {
            match member {
                ast::StructMember::Method(method) => self.method(method, members, context),
                ast::StructMember::Constructor(constructor) => {
                    self.constructor(constructor, members, context)
                }
                ast::StructMember::Constant(constant) => self.visit(constant, members),
                ast::StructMember::Field(field) => self.visit(field, members),
            }
        }
        self.current_type = owner;
    }

    pub(super) fn prepare_enum(
        &mut self,
        enumeration: &ast::EnumDefinition,
        scope: ScopeId,
    ) -> (ScopeId, ScopeId) {
        if let Some(&scopes) = self.type_contexts.get(&id(enumeration)) {
            return scopes;
        }
        let declaration = &enumeration.declaration;
        let symbol = self.register_type(enumeration, &declaration.name, SymbolKind::Enum, scope);
        self.mark(declaration, scope);
        self.mark_only(&declaration.name, scope);
        let (context, members) = self.type_scopes(symbol, scope);
        for variant in &enumeration.variants {
            if self.reserved_layout_property(&variant.name) {
                continue;
            }
            if let Some(variant_symbol) = self.register(
                &variant.name,
                &variant.name.text,
                SymbolKind::Variant,
                id(variant),
                members,
            ) {
                self.symbols.attach_access(
                    variant_symbol,
                    self.current_module,
                    enumeration.visibility,
                );
            }
            self.mark_only(variant, members);
        }
        self.type_contexts
            .insert(id(enumeration), (context, members));
        (context, members)
    }

    pub(super) fn enumeration(&mut self, enumeration: &ast::EnumDefinition, scope: ScopeId) {
        let (context, members) = self.prepare_enum(enumeration, scope);
        if let Some(qualifier) = &enumeration.read {
            self.visit(qualifier, context);
        }
        if let Some(qualifier) = &enumeration.scoped {
            self.visit(qualifier, context);
        }
        if let Some(qualifier) = &enumeration.not_send {
            self.visit(qualifier, context);
        }
        let previous_type = self.current_type;
        self.current_type = self.type_symbols[&id(enumeration)];
        let declaration = &enumeration.declaration;
        let mut generics = self.annotations(&enumeration.annotations, context);
        for parameter in &declaration.parameters {
            self.mark_only(parameter, context);
            if let Some(symbol) = self.register(
                parameter,
                &parameter.text,
                SymbolKind::TypeParameter,
                id(parameter),
                context,
            ) {
                generics.push(symbol);
            }
        }
        if let Some(symbol) = self.type_symbols[&id(enumeration)] {
            self.symbols.attach_generics(symbol, generics);
        }
        for variant in &enumeration.variants {
            self.visit(variant, members);
        }
        self.current_type = previous_type;
    }

    fn constructor(
        &mut self,
        constructor: &ast::ConstructorDefinition,
        members: ScopeId,
        context: ScopeId,
    ) {
        self.mark(constructor, members);
        self.mark_only(&constructor.name, members);
        let scope = self.new_scope_for(id(constructor), context);
        let previous_receiver = self.current_receiver;
        self.visit(&constructor.receiver, scope);
        self.current_receiver = self.register(
            &constructor.receiver,
            "self",
            SymbolKind::Parameter,
            id(&constructor.receiver),
            scope,
        );
        for parameter in &constructor.parameters {
            self.parameter(parameter, scope);
        }
        if let Some(annotation) = &constructor.return_clauses {
            self.return_clauses(annotation, scope);
        }
        self.visit(&constructor.body, scope);
        self.current_receiver = previous_receiver;
    }

    fn method(&mut self, method: &ast::MethodDefinition, members: ScopeId, context: ScopeId) {
        self.mark(method, members);
        self.mark(&method.header, members);
        self.mark_only(&method.header.name, members);
        let scope = self.new_scope_for(id(method), context);
        let previous_receiver = self.current_receiver;
        self.current_receiver = None;
        let generics = self.annotations(&method.header.annotations, scope);
        self.owner_generics(&method.header.name, id(method), members, generics);
        if let Some(receiver) = &method.header.receiver {
            self.visit(receiver.as_component(), scope);
            self.current_receiver = self.register(
                receiver.as_component(),
                "self",
                SymbolKind::Parameter,
                id(receiver),
                scope,
            );
        }
        for parameter in &method.header.parameters {
            self.parameter(parameter, scope);
        }
        if let Some(marker) = &method.header.return_scope {
            self.visit(marker, scope);
        }
        if let Some(ty) = &method.header.return_type {
            self.visit(ty.as_component(), scope);
        }
        if let Some(annotation) = &method.header.return_clauses {
            self.return_clauses(annotation, scope);
        }
        if let Some(props) = &method.header.properties {
            self.mark_only(props, scope);
        }
        self.visit(&method.body, scope);
        self.current_receiver = previous_receiver;
    }
}
