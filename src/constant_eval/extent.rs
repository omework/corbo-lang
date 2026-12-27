//! Extents are needed to intern types, before placement can provide layout
//! constants. Evaluate the declaration-time integer fragment on saved ASTs.
use super::{ConstantData, ConstantValue, arithmetic, id};
use crate::{
    Program,
    ast::{self, Expression as E},
    types::{Type, TypeTable},
};
use std::collections::{HashMap, HashSet};
fn arithmetic_error(err: super::ConstantErrorKind) -> String {
    match err {
        super::ConstantErrorKind::DivisionByZero => "division by zero in array length",
        super::ConstantErrorKind::InvalidShift => "invalid shift in array length",
        super::ConstantErrorKind::Overflow(_) => "array length must fit usize",
        _ => "invalid array length arithmetic",
    }
    .to_owned()
}

pub(crate) fn length(
    program: &Program,
    types: &mut TypeTable,
    expression: &ast::Expression,
) -> Result<u64, String> {
    let ty = types
        .intern(Type::Builtin(ast::BuiltinTypeKind::Usize))
        .map_err(|e| e.to_string())?;
    fn evaluate(
        p: &Program,
        types: &TypeTable,
        ty: crate::types::TypeId,
        e: &ast::Expression,
        active: &mut HashSet<crate::symbol::SymbolId>,
        cache: &mut HashMap<crate::symbol::SymbolId, ConstantValue>,
        depth: usize,
    ) -> Result<ConstantValue, String> {
        if depth > 256 {
            return Err("array length expression is too deep".into());
        }
        let mut next =
            |expr: &ast::Expression| evaluate(p, types, ty, expr, active, cache, depth + 1);
        let invalid = || "expected a compile-time usize array length".to_string();
        let data = match e {
            E::Literal(ast::Literal::Integer(i)) => {
                ConstantData::Integer(i.digits.parse().map_err(|_| "array length overflow")?)
            }
            E::Name(_) if p.resolutions().layout_reference(id(e)).is_some() => {
                let query = p.resolutions().layout_reference(id(e)).unwrap();
                let kind = query
                    .builtin
                    .ok_or("this layout is unavailable until after array length resolution")?;
                let layout = crate::memory::Abi::default()
                    .builtin(kind)
                    .map_err(|_| invalid())?;
                ConstantData::Integer(match query.property {
                    ast::LayoutProperty::Size => layout.size,
                    ast::LayoutProperty::Align => layout.align,
                } as i128)
            }
            E::Name(_) => {
                let symbol = p.symbol_of(id(e)).ok_or_else(invalid)?;
                if let Some(value) = cache.get(&symbol) {
                    return Ok(value.clone());
                }
                let declaration = p.declaration(symbol).ok_or_else(invalid)?;
                let definition = declaration
                    .as_any()
                    .downcast_ref::<ast::ConstantDefinition>()
                    .ok_or_else(invalid)?;
                if !active.insert(symbol) {
                    return Err("cyclic constant in array length".into());
                }
                let value = evaluate(p, types, ty, &definition.value, active, cache, depth + 1)?;
                active.remove(&symbol);
                cache.insert(symbol, value.clone());
                value.data
            }
            E::TypeLayout(query) => {
                let ast::LayoutType::Whole(ast::Type::Builtin(t)) = &query.ty else {
                    return Err(
                        "this layout is unavailable until after array length resolution".into(),
                    );
                };
                let layout = crate::memory::Abi::default()
                    .builtin(t.kind)
                    .map_err(|_| invalid())?;
                ConstantData::Integer(match query.property {
                    ast::LayoutProperty::Size => layout.size,
                    ast::LayoutProperty::Align => layout.align,
                } as i128)
            }
            E::Binary(b) => {
                arithmetic::binary(types, ty, b.operator.kind, next(&b.left)?, next(&b.right)?)
                    .map_err(arithmetic_error)?
            }
            E::Unary(u) => arithmetic::unary(types, ty, u.operator.kind, next(&u.operand)?.data)
                .map_err(arithmetic_error)?,
            _ => return Err(invalid()),
        };
        arithmetic::validate(types, ty, &data).map_err(|_| "array length must fit usize")?;
        Ok(ConstantValue { ty, data })
    }
    let ConstantData::Integer(n) = evaluate(
        program,
        types,
        ty,
        expression,
        &mut HashSet::new(),
        &mut HashMap::new(),
        0,
    )?
    .data
    else {
        return Err("expected integer array length".into());
    };
    Ok(n as u64)
}
