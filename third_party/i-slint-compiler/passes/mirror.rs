// Copyright © 2027 MatsuokaJuri
// SPDX-License-Identifier: GPL-3.0-only

//! Mirrors the whole user interface for languages written from right to left.
//!
//! This pass is Ariadne's; Slint has no layout direction. It does something only when the document
//! exports a global `Flow` with a `bool` property `rtl` and a `length` property `width`, the width
//! of the window. While `rtl` is true, every element sits as far from the right edge of its parent
//! as its `x` says it should from the left edge. The `.slint` code is written from left to right
//! throughout, and everything in it keeps that meaning: `x`, the `mouse-x` and `pressed-x` of a
//! `TouchArea`, `absolute-position` (within the mirrored window), the alignment of text. Only what
//! is drawn changes, and where the pointer finds it.
//!
//! An element may declare one of two `bool` properties:
//!
//! - `ltr`: while it is true, nothing below the element is mirrored, in the components used there
//!   either, up to the next element that declares one. Pictures, pages and the progress of
//!   something playing go from left to right in every language.
//! - `mirrored`, without a value: this pass sets it to whether what is below the element is
//!   mirrored, for what has to be turned by hand, such as arrows.

use std::collections::HashMap;
use std::rc::Rc;

use smol_str::{SmolStr, format_smolstr};

use crate::element_type::{ElementType, PropertyLookupMode};
use crate::expression_tree::Expression;
use crate::langtype::Type;
use crate::namedreference::NamedReference;
use crate::object_tree::{self, Component, Document, ElementRc, PropertyDeclaration};

const GLOBAL: &str = "Flow";
const LTR: &str = "ltr";
const MIRRORED: &str = "mirrored";
/// What a `TouchArea` measures from its left edge, and the property that measures from the edge
/// a line of text starts at.
const POINTER: [(&str, &str); 2] =
    [("mouse-x", "mirrored-mouse-x"), ("pressed-x", "mirrored-pressed-x")];

pub struct Mirror {
    rtl: NamedReference,
    width: NamedReference,
    /// The components used where `ltr` may be true, and the property of their root element through
    /// which they are told.
    told: HashMap<*const Component, SmolStr>,
}

/// What an element's children need to know.
#[derive(Clone, Default)]
struct Around {
    parent: Option<ElementRc>,
    /// Nothing is mirrored while this is true.
    ltr: Option<NamedReference>,
}

impl Mirror {
    pub fn new(doc: &Document) -> Option<Self> {
        let global = doc.exports.iter().find_map(|(name, what)| {
            what.as_ref().left().filter(|c| c.is_global() && name.as_str() == GLOBAL)
        })?;
        let root = &global.root_element;
        let ty = |name| {
            root.borrow().lookup_property(name, PropertyLookupMode::ComponentLocal).property_type
        };
        (ty("rtl") == Type::Bool && ty("width") == Type::LogicalLength).then(|| Self {
            rtl: NamedReference::new(root, "rtl".into()),
            width: NamedReference::new(root, "width".into()),
            told: tell(doc),
        })
    }

    pub fn apply(&self, component: &Rc<Component>) {
        if component.is_global() {
            return;
        }
        let start = Around {
            parent: None,
            ltr: self
                .told
                .get(&Rc::as_ptr(component))
                .map(|name| NamedReference::new(&component.root_element, name.clone())),
        };
        let mut pointers = Vec::new();
        object_tree::visit_all_named_references(component, &mut |nr| {
            let Some((_, name)) = POINTER.iter().find(|(from, _)| nr.name() == from) else {
                return;
            };
            let elem = nr.element();
            if is_builtin(&elem, &["TouchArea"]) {
                let to = NamedReference::new(&elem, SmolStr::new_static(name));
                pointers.push((std::mem::replace(nr, to), elem));
            }
        });
        let mut places = Vec::new();
        object_tree::visit_all_named_references(component, &mut |nr| {
            let elem = nr.element();
            if nr.name() == "absolute-position" && !places.iter().any(|e| Rc::ptr_eq(e, &elem)) {
                places.push(elem);
            }
        });
        object_tree::recurse_elem_including_sub_components_no_borrow(
            component,
            &start,
            &mut |elem, around| {
                // The component it stands for was visited with the same surroundings.
                if elem.borrow().repeated.is_some() {
                    return Around::default();
                }
                let own = declares(elem, LTR).then(|| NamedReference::new(elem, LTR.into()));
                let ltr = own.or_else(|| around.ltr.clone());
                if let Some(parent) = &around.parent {
                    self.place(elem, parent, around.ltr.as_ref());
                }
                self.align(elem, around.ltr.as_ref());
                let base = elem.borrow().base_type.clone();
                if let (ElementType::Component(base), Some(ltr)) = (base, &ltr)
                    && let Some(name) = self.told.get(&Rc::as_ptr(&base))
                {
                    elem.borrow_mut().set_binding(name.clone(), read(ltr).into());
                }
                if declares(elem, MIRRORED) {
                    let is = self.condition(ltr.as_ref());
                    elem.borrow_mut().set_binding(MIRRORED.into(), is.into());
                }
                for (from, _) in pointers.iter().filter(|(_, e)| Rc::ptr_eq(e, elem)) {
                    self.point(elem, from, ltr.as_ref());
                }
                Around { parent: Some(elem.clone()), ltr }
            },
        );
        for elem in places {
            self.locate(&elem);
        }
    }

    /// Whether something is mirrored where `ltr` decides.
    fn condition(&self, ltr: Option<&NamedReference>) -> Expression {
        match ltr {
            Some(ltr) => {
                let not = Expression::UnaryOp { sub: read(ltr).into(), op: '!' };
                binary(read(&self.rtl), '&', not)
            }
            None => read(&self.rtl),
        }
    }

    /// Draws the element as far from the right as it should be from the left.
    fn place(&self, elem: &ElementRc, parent: &ElementRc, ltr: Option<&NamedReference>) {
        // Without an `x`, it is as wide as its parent.
        if !elem.borrow().is_binding_set("x", false) {
            return;
        }
        let Some(own) = elem.borrow().geometry_props.clone() else { return };
        let Some(around) = parent.borrow().geometry_props.as_ref().map(|g| g.width.clone()) else {
            return;
        };
        let x = self.turned(ltr, &around, &own.x, Some(&own.width));
        let at = declare(elem, "mirrored-x", x);
        elem.borrow_mut().geometry_props.as_mut().unwrap().x = at;
    }

    /// Where the pointer is, measured from the edge a line of text starts at.
    fn point(&self, elem: &ElementRc, from: &NamedReference, ltr: Option<&NamedReference>) {
        let Some(own) = elem.borrow().geometry_props.clone() else { return };
        let name = POINTER.iter().find(|(name, _)| from.name() == name).unwrap().1;
        let at = self.turned(ltr, &own.width, from, None);
        declare(elem, name, at);
    }

    /// `x` in a space `around` wide, measured from its other side while something is mirrored:
    /// the place of a point, or of something with a width of its own.
    fn turned(
        &self,
        ltr: Option<&NamedReference>,
        around: &NamedReference,
        x: &NamedReference,
        width: Option<&NamedReference>,
    ) -> Expression {
        let mut from_right = binary(read(around), '-', read(x));
        if let Some(width) = width {
            from_right = binary(from_right, '-', read(width));
        }
        choose(self.condition(ltr), from_right, read(x))
    }

    /// An element's place in the window, as if the window was not mirrored.
    fn locate(&self, elem: &ElementRc) {
        let Some(own) = elem.borrow().geometry_props.clone() else { return };
        let at = elem.borrow().binding("absolute-position").map(|b| b.expression.clone());
        let Some(at) = at else { return };
        let Type::Struct(ty) = at.ty() else { return };
        let field = |name: &'static str| Expression::StructFieldAccess {
            base: at.clone().into(),
            name: SmolStr::new_static(name),
        };
        let from_right = binary(binary(read(&self.width), '-', field("x")), '-', read(&own.width));
        let values = [
            (SmolStr::new_static("x"), choose(read(&self.rtl), from_right, field("x"))),
            (SmolStr::new_static("y"), field("y")),
        ];
        let at = Expression::Struct { ty, values: values.into_iter().collect() };
        elem.borrow_mut().set_binding("absolute-position".into(), at.into());
    }

    /// Text starts at the right, also when it is a name in Latin letters.
    fn align(&self, elem: &ElementRc, ltr: Option<&NamedReference>) {
        const NAME: &str = "horizontal-alignment";
        if !is_builtin(elem, &["Text", "StyledText", "TextInput"]) {
            return;
        }
        let ty =
            elem.borrow().lookup_property(NAME, PropertyLookupMode::ComponentLocal).property_type;
        let Type::Enumeration(ty) = ty else { return };
        let side = |name: &str| {
            Expression::EnumerationValue(ty.clone().try_value_from_string(name).unwrap())
        };
        if let Some(mut own) = elem.borrow().binding_mut(NAME) {
            if own.two_way_bindings.is_empty()
                && let Some(other) = other_side(&own.expression, &side)
            {
                own.expression = choose(self.condition(ltr), other, own.expression.clone());
            }
            return;
        }
        // What a component is made of is given its alignment in there.
        if matches!(elem.borrow().base_type, ElementType::Builtin(_)) {
            let align = choose(self.condition(ltr), side("right"), side("start"));
            elem.borrow_mut().set_binding(NAME.into(), align.into());
        }
    }
}

/// The components used where something may be kept from being mirrored, from the inside out.
fn tell(doc: &Document) -> HashMap<*const Component, SmolStr> {
    // The component, the one it is used in, and whether an `ltr` in there decides for it.
    let mut uses = Vec::new();
    doc.visit_all_used_components(|component| {
        if component.is_global() {
            return;
        }
        object_tree::recurse_elem_including_sub_components_no_borrow(
            component,
            &false,
            &mut |elem, kept| {
                let kept = *kept || declares(elem, LTR);
                if elem.borrow().repeated.is_none()
                    && let ElementType::Component(base) = &elem.borrow().base_type
                {
                    uses.push((base.clone(), Rc::as_ptr(component), kept));
                }
                kept
            },
        );
    });
    let mut told = HashMap::new();
    loop {
        let before = told.len();
        for (base, user, kept) in &uses {
            if (*kept || told.contains_key(user)) && !told.contains_key(&Rc::as_ptr(base)) {
                let name = format_smolstr!("around-ltr-{}", told.len());
                base.root_element.borrow_mut().property_declarations.insert(
                    name.clone(),
                    PropertyDeclaration {
                        property_type: Type::Bool,
                        synthesized: true,
                        ..Default::default()
                    },
                );
                told.insert(Rc::as_ptr(base), name);
            }
        }
        if told.len() == before {
            return told;
        }
    }
}

/// The same alignment from the other side, if it is made of constants.
fn other_side(e: &Expression, side: &dyn Fn(&str) -> Expression) -> Option<Expression> {
    match e {
        Expression::EnumerationValue(v) => {
            Some(side(match v.enumeration.values[v.value].as_str() {
                "start" | "left" => "right",
                "end" | "right" => "left",
                other => other,
            }))
        }
        Expression::Condition { condition, true_expr, false_expr, .. } => Some(choose(
            (**condition).clone(),
            other_side(true_expr, side)?,
            other_side(false_expr, side)?,
        )),
        _ => None,
    }
}

fn declare(elem: &ElementRc, name: &'static str, value: Expression) -> NamedReference {
    let declaration = PropertyDeclaration {
        property_type: Type::LogicalLength,
        synthesized: true,
        ..Default::default()
    };
    let mut e = elem.borrow_mut();
    e.property_declarations.insert(name.into(), declaration);
    e.set_binding(name.into(), value.into());
    drop(e);
    NamedReference::new(elem, SmolStr::new_static(name))
}

fn declares(elem: &ElementRc, name: &str) -> bool {
    let elem = elem.borrow();
    elem.property_declarations.get(name).is_some_and(|d| d.property_type == Type::Bool)
}

fn is_builtin(elem: &ElementRc, names: &[&str]) -> bool {
    elem.borrow().builtin_type().is_some_and(|b| names.contains(&b.name.as_str()))
}

fn read(nr: &NamedReference) -> Expression {
    Expression::PropertyReference(nr.clone())
}

fn binary(lhs: Expression, op: char, rhs: Expression) -> Expression {
    Expression::BinaryExpression { lhs: lhs.into(), op, rhs: rhs.into(), source_location: None }
}

fn choose(condition: Expression, yes: Expression, no: Expression) -> Expression {
    Expression::Condition {
        condition: condition.into(),
        true_expr: yes.into(),
        false_expr: no.into(),
        source_location: None,
    }
}
