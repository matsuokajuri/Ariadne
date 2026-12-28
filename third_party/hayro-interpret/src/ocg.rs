use hayro_syntax::object::dict::keys::{BASE_STATE, D, OCGS, OCMD, OCPROPERTIES, OFF, ON, P, TYPE};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};
use hayro_syntax::xref::XRef;
use std::collections::HashSet;

pub(crate) struct OcgState {
    inactive_ocgs: HashSet<ObjectIdentifier>,
    visibility_stack: Vec<bool>,
}

impl OcgState {
    fn dummy() -> Self {
        Self {
            inactive_ocgs: HashSet::default(),
            visibility_stack: vec![],
        }
    }

    pub(crate) fn from_catalog(catalog: &Dict<'_>, xref: &XRef) -> Self {
        let Some(oc_properties) = catalog.get::<Dict<'_>>(OCPROPERTIES) else {
            return Self::dummy();
        };

        let Some(config) = oc_properties.get::<Dict<'_>>(D) else {
            return Self::dummy();
        };

        let mut inactive = HashSet::new();

        let base_state = config
            .get::<Name<'_>>(BASE_STATE)
            .and_then(|b| BaseState::from_name(b.as_ref()));

        if base_state.unwrap_or(BaseState::On) == BaseState::Off
            && let Some(ocgs) = oc_properties.get::<Array<'_>>(OCGS)
        {
            for item in ocgs.raw_iter() {
                if let Some(ref_) = item.as_obj_ref() {
                    let id: ObjectIdentifier = ref_.into();
                    inactive.insert(id);
                }
            }
        }

        let mut read_ocg_array = |key, insert_active: bool| {
            if let Some(arr) = config.get::<Array<'_>>(key) {
                for item in arr.raw_iter() {
                    if let Some(ref_) = item.as_obj_ref() {
                        let id: ObjectIdentifier = ref_.into();
                        if insert_active {
                            inactive.remove(&id);
                        } else {
                            inactive.insert(id);
                        }
                    }
                }
            }
        };

        read_ocg_array(ON, true);
        read_ocg_array(OFF, false);

        // What a layer says about being viewed comes before what the document starts with.
        let automatic = viewed_by_usage(&config);
        if let Some(ocgs) = oc_properties.get::<Array<'_>>(OCGS) {
            for item in ocgs.raw_iter() {
                let Some(ref_) = item.as_obj_ref() else {
                    continue;
                };
                let id: ObjectIdentifier = ref_.into();
                match xref.get::<Dict<'_>>(id).and_then(|ocg| view_state(&ocg)) {
                    Some(false) => {
                        inactive.insert(id);
                    }
                    Some(true) if automatic.contains(&id) => {
                        inactive.remove(&id);
                    }
                    _ => {}
                }
            }
        }

        Self {
            inactive_ocgs: inactive,
            visibility_stack: Vec::new(),
        }
    }

    pub(crate) fn begin_single_oc(&mut self, ocg_id: ObjectIdentifier) {
        let is_active = !self.inactive_ocgs.contains(&ocg_id);
        let visible = self.is_visible() && is_active;
        self.visibility_stack.push(visible);
    }

    pub(crate) fn begin_ocmd(&mut self, ocmd: &Dict<'_>) {
        if let Some(expression) = ocmd.get::<Array<'_>>(b"VE")
            && let Some(is_active) = self.evaluate(&expression, 0)
        {
            let visible = self.is_visible() && is_active;
            self.visibility_stack.push(visible);
            return;
        }

        let policy = ocmd
            .get::<Name<'_>>(P)
            .and_then(|n| OcmdPolicy::from_name(n.as_ref()))
            .unwrap_or(OcmdPolicy::AnyOn);

        let mut ocg_ids: Vec<ObjectIdentifier> = Vec::new();

        if let Some(arr) = ocmd.get::<Array<'_>>(OCGS) {
            for item in arr.raw_iter() {
                if let Some(ref_) = item.as_obj_ref() {
                    ocg_ids.push(ref_.into());
                }
            }
        } else if let Some(ref_) = ocmd.get_ref(OCGS) {
            ocg_ids.push(ref_.into());
        }

        let is_active = if ocg_ids.is_empty() {
            true
        } else {
            match policy {
                OcmdPolicy::AllOn => ocg_ids.iter().all(|id| !self.inactive_ocgs.contains(id)),
                OcmdPolicy::AnyOn => ocg_ids.iter().any(|id| !self.inactive_ocgs.contains(id)),
                OcmdPolicy::AnyOff => ocg_ids.iter().any(|id| self.inactive_ocgs.contains(id)),
                OcmdPolicy::AllOff => ocg_ids.iter().all(|id| self.inactive_ocgs.contains(id)),
            }
        };

        let visible = self.is_visible() && is_active;
        self.visibility_stack.push(visible);
    }

    /// Evaluate a visibility expression.
    fn evaluate(&self, expression: &Array<'_>, depth: u32) -> Option<bool> {
        const MAX_DEPTH: u32 = 32;

        if depth > MAX_DEPTH {
            return None;
        }

        let mut resolved = expression.iter::<Object<'_>>();
        let Some(Object::Name(operator)) = resolved.next() else {
            return None;
        };
        let mut operands =
            expression
                .raw_iter()
                .skip(1)
                .zip(resolved)
                .filter_map(|(raw, operand)| match (raw, operand) {
                    (_, Object::Array(nested)) => self.evaluate(&nested, depth + 1),
                    (MaybeRef::Ref(ref_), _) => Some(!self.inactive_ocgs.contains(&ref_.into())),
                    _ => None,
                });

        match operator.as_ref() {
            b"And" => Some(operands.all(|on| on)),
            b"Or" => Some(operands.any(|on| on)),
            b"Not" => Some(!operands.next()?),
            _ => None,
        }
    }

    pub(crate) fn begin_ocg(&mut self, props: &Dict<'_>, ref_id: ObjectIdentifier) {
        match props.get::<Name<'_>>(TYPE).as_deref() {
            Some(OCMD) => self.begin_ocmd(props),
            _ => self.begin_single_oc(ref_id),
        }
    }

    pub(crate) fn begin_marked_content(&mut self) {
        let visible = self.is_visible();
        self.visibility_stack.push(visible);
    }

    pub(crate) fn end_marked_content(&mut self) {
        self.visibility_stack.pop();
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visibility_stack.last().copied().unwrap_or(true)
    }
}

/// Whether a layer wants to be seen on screen, if it says so.
fn view_state(ocg: &Dict<'_>) -> Option<bool> {
    let view = ocg.get::<Dict<'_>>(b"Usage")?.get::<Dict<'_>>(b"View")?;
    match view.get::<Name<'_>>(b"ViewState")?.as_ref() {
        b"ON" => Some(true),
        b"OFF" => Some(false),
        _ => None,
    }
}

/// The layers whose usage decides whether they are seen on screen.
fn viewed_by_usage(config: &Dict<'_>) -> HashSet<ObjectIdentifier> {
    let mut ids = HashSet::new();
    let Some(usages) = config.get::<Array<'_>>(b"AS") else {
        return ids;
    };

    for usage in usages.iter::<Dict<'_>>() {
        let is_view = usage
            .get::<Name<'_>>(b"Event")
            .is_some_and(|e| e.as_ref() == b"View")
            && usage
                .get::<Array<'_>>(b"Category")
                .is_some_and(|c| c.iter::<Name<'_>>().any(|c| c.as_ref() == b"View"));

        if is_view && let Some(ocgs) = usage.get::<Array<'_>>(OCGS) {
            ids.extend(
                ocgs.raw_iter()
                    .filter_map(|item| item.as_obj_ref())
                    .map(ObjectIdentifier::from),
            );
        }
    }

    ids
}

impl Default for OcgState {
    fn default() -> Self {
        Self::dummy()
    }
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
enum BaseState {
    On,
    Off,
    Unchanged,
}

impl BaseState {
    fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"ON" => Some(Self::On),
            b"OFF" => Some(Self::Off),
            b"Unchanged" => Some(Self::Unchanged),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
enum OcmdPolicy {
    AllOn,
    AnyOn,
    AnyOff,
    AllOff,
}

impl OcmdPolicy {
    fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"AllOn" => Some(Self::AllOn),
            b"AnyOn" => Some(Self::AnyOn),
            b"AnyOff" => Some(Self::AnyOff),
            b"AllOff" => Some(Self::AllOff),
            _ => None,
        }
    }
}
