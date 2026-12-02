//! Request-scoped bump storage with ownership of heap-backed property values.
//!
//! `bumpalo::Bump` does not run destructors. Graph views can remain `Copy`, but
//! their `Value::String`, `Array` and `Object` payloads must have a real owner.
//! This arena owns those payloads until exclusive reset or arena destruction.

use crate::protocol::value::Value;
use std::{cell::RefCell, ops::Deref, slice};

/// Temporary graph storage that releases property payloads at the request boundary.
///
/// Immutable dereferencing exposes bump allocation helpers, but deliberately no
/// `DerefMut`: clearing the bump without clearing property ownership is forbidden.
/// A reset cannot invalidate a property reference that is still in use:
///
/// ```compile_fail
/// use helix_db::{protocol::value::Value, utils::{arena::Arena, properties::ImmutablePropertiesMap}};
/// let mut arena = Arena::new();
/// let properties = ImmutablePropertiesMap::new(
///     1, std::iter::once(("name", Value::String("example".into()))), &arena,
/// );
/// let value = properties.get("name");
/// arena.reset();
/// println!("{value:?}");
/// ```
#[derive(Default)]
pub struct Arena {
    property_values: RefCell<Vec<Vec<Value>>>,
    bump: bumpalo::Bump,
}

impl Arena {
    /// Creates an empty request arena.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops owned property values recursively, then resets the bump storage.
    pub fn reset(&mut self) {
        self.property_values.get_mut().clear();
        self.bump.reset();
    }

    pub(crate) fn alloc_property_values(&self, values: Vec<Value>) -> &[Value] {
        if values.is_empty() {
            return &[];
        }
        let (pointer, len) = (values.as_ptr(), values.len());
        self.property_values.borrow_mut().push(values);
        // SAFETY: Moving a Vec during registry growth does not move its buffer.
        // No inner Vec is mutated or reallocated after registration; unlike
        // Box, moving a Vec does not assert uniqueness over its contents.
        // The private registry only appends through shared references. Removing
        // values requires exclusive reset or destruction, neither of which can
        // occur while this arena-bound shared reference is still in use.
        unsafe { slice::from_raw_parts(pointer, len) }
    }
}

impl Deref for Arena {
    type Target = bumpalo::Bump;

    fn deref(&self) -> &Self::Target {
        &self.bump
    }
}
