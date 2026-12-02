//! Original-mimalloc ownership regressions: live allocations, not RSS or caches.
//! Synthetic data only; no database, network, provider or production state.
#![cfg(not(feature = "profiling-dhat"))]

use helix_db::{
    helix_engine::{
        storage_core::{
            HelixGraphStorage, storage_methods::StorageMethods, version_info::VersionInfo,
        },
        traversal_core::config::Config,
        vector_core::vector::HVector,
    },
    protocol::value::Value,
    utils::{
        arena::Arena,
        items::{Edge, Node},
        properties::ImmutablePropertiesMap,
    },
};
use std::{
    collections::BTreeMap,
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};

const PAYLOAD: usize = 16 * 1024;
const ROUNDS: usize = 256;

type Visitor =
    unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void, usize, *mut c_void) -> bool;

unsafe extern "C" {
    fn mi_heap_get_default() -> *mut c_void;
    fn mi_heap_visit_blocks(
        heap: *const c_void,
        all: bool,
        visitor: Option<Visitor>,
        arg: *mut c_void,
    ) -> bool;
    fn mi_collect(force: bool);
}

#[derive(Default)]
struct Blocks {
    addresses: Vec<usize>,
    payload_size_only: bool,
    live: usize,
}

unsafe extern "C" fn visit(
    _heap: *const c_void,
    _area: *const c_void,
    block: *mut c_void,
    size: usize,
    arg: *mut c_void,
) -> bool {
    // SAFETY: The synchronous visitor receives a live, exclusive context. It
    // never allocates, frees, or dereferences any tracked allocation address.
    let blocks = unsafe { &mut *arg.cast::<Blocks>() };
    if !block.is_null()
        && if blocks.payload_size_only {
            size == PAYLOAD
        } else {
            blocks.addresses.contains(&(block as usize))
        }
    {
        blocks.live += 1;
    }
    true
}

impl Blocks {
    fn string(&mut self, value: &Value) {
        let Value::String(text) = value else {
            panic!("expected synthetic string")
        };
        self.addresses.push(text.as_ptr() as usize);
    }

    fn count(&mut self, collect: bool) -> usize {
        self.live = 0;
        // SAFETY: Inspect only this test thread's original mimalloc heap. The
        // context lives for the full walk and the callback does not allocate.
        let complete = unsafe {
            if collect {
                mi_collect(true);
            }
            mi_heap_visit_blocks(
                mi_heap_get_default(),
                true,
                Some(visit),
                (self as *mut Self).cast(),
            )
        };
        assert!(complete, "mimalloc walk must complete");
        self.live
    }
}

fn text() -> Value {
    Value::String("x".repeat(PAYLOAD))
}

#[test]
fn property_ownership_walker_sees_live_and_freed_control_values() {
    let mut blocks = Blocks::default();
    let values: Vec<_> = (0..ROUNDS).map(|_| text()).collect();
    for value in &values {
        blocks.string(value);
    }
    assert_eq!(blocks.count(false), ROUNDS);
    drop(values);
    assert_eq!(blocks.count(false), 0);
    assert_eq!(blocks.count(true), 0);
}

#[test]
fn property_ownership_drops_constructor_strings_with_arena() {
    let mut blocks = Blocks::default();
    let arena = Arena::new();
    for _ in 0..ROUNDS {
        let value = text();
        blocks.string(&value);
        let map = ImmutablePropertiesMap::new(1, std::iter::once(("content", value)), &arena);
        assert!(map.get("content").is_some());
    }
    assert_eq!(
        blocks.count(false),
        ROUNDS,
        "positive control before arena destruction"
    );
    drop(arena);
    assert_eq!(blocks.count(false), 0);
    assert_eq!(blocks.count(true), 0);
}

#[test]
fn property_ownership_decoded_strings_release_on_reset_and_reuse() {
    let bytes = bincode::serialize(&BTreeMap::from([("content", text())])).unwrap();
    let mut blocks = Blocks::default();
    let mut arena = Arena::new();
    for _ in 0..3 {
        blocks.addresses.clear();
        for _ in 0..ROUNDS {
            let map = ImmutablePropertiesMap::from_bincode_bytes(&bytes, &arena).unwrap();
            blocks.string(map.get("content").unwrap());
            assert_eq!(bincode::serialize(&map).unwrap(), bytes);
        }
        assert_eq!(blocks.count(false), ROUNDS);
        arena.reset();
        assert_eq!(blocks.count(false), 0);
        assert_eq!(blocks.count(true), 0);
    }
}

#[test]
fn property_ownership_recursively_drops_arrays_objects_and_keys() {
    let mut blocks = Blocks::default();
    let arena = Arena::new();
    let key = "k".repeat(PAYLOAD);
    blocks.addresses.push(key.as_ptr() as usize);
    let value = text();
    blocks.string(&value);
    let array = vec![value];
    blocks.addresses.push(array.as_ptr() as usize);
    let nested = Value::Object(std::collections::HashMap::from([(
        key,
        Value::Array(array),
    )]));
    let map = ImmutablePropertiesMap::new(1, std::iter::once(("nested", nested)), &arena);
    assert!(matches!(map.get("nested"), Some(Value::Object(_))));
    assert_eq!(blocks.count(false), 3);
    drop(arena);
    assert_eq!(blocks.count(true), 0);
}

#[test]
fn property_ownership_copy_views_and_borrows_survive_registry_growth() {
    let arena = Arena::new();
    let first = ImmutablePropertiesMap::new(1, std::iter::once(("content", text())), &arena);
    let alias = first;
    let value = first.get("content").unwrap();
    for _ in 0..ROUNDS {
        let _map = ImmutablePropertiesMap::new(1, std::iter::once(("content", text())), &arena);
    }
    assert_eq!(alias.get("content").unwrap(), value);
    assert_eq!(value, &text());
}

#[test]
fn property_ownership_iterator_error_drops_partial_values_immediately() {
    let arena = Arena::new();
    let mut blocks = Blocks::default();
    let value = text();
    blocks.string(&value);
    assert_eq!(blocks.count(false), 1);
    let entries = [Ok(("first", value)), Err("synthetic failure")];
    assert!(ImmutablePropertiesMap::new_from_try(2, entries.into_iter(), &arena).is_err());
    assert_eq!(
        blocks.count(false),
        0,
        "failure must not retain values until reset"
    );
}

#[test]
fn property_ownership_length_panics_drop_partial_values() {
    for (declared, actual) in [(2, 1), (1, 2)] {
        let arena = Arena::new();
        let mut blocks = Blocks::default();
        let values: Vec<_> = (0..actual)
            .map(|_| {
                let value = text();
                blocks.string(&value);
                ("content", value)
            })
            .collect();
        assert_eq!(blocks.count(false), actual);
        let result = catch_unwind(AssertUnwindSafe(|| {
            ImmutablePropertiesMap::new(declared, values.into_iter(), &arena)
        }));
        assert!(result.is_err());
        assert_eq!(blocks.count(false), 0);
    }
}

#[test]
fn property_ownership_truncated_bincode_does_not_accumulate_partial_strings() {
    let bytes =
        bincode::serialize(&BTreeMap::from([("first", text()), ("second", text())])).unwrap();
    let truncated = &bytes[..bytes.len() - PAYLOAD / 2];
    let arena = Arena::new();
    let mut blocks = Blocks {
        payload_size_only: true,
        ..Blocks::default()
    };
    let baseline = blocks.count(true);
    for _ in 0..ROUNDS {
        assert!(ImmutablePropertiesMap::from_bincode_bytes(truncated, &arena).is_err());
    }
    assert_eq!(blocks.count(true), baseline);
}

#[test]
fn property_ownership_node_edge_vector_decode_preserves_wire_and_releases_values() {
    let properties = Some(BTreeMap::from([("content", text())]));
    let node_bytes = bincode::serialize(&("label", 1u8, &properties)).unwrap();
    let edge_bytes = bincode::serialize(&("label", 1u8, 10u128, 20u128, &properties)).unwrap();
    let vector_bytes = bincode::serialize(&("label", 1u8, false, &properties)).unwrap();
    let mut blocks = Blocks::default();
    let arena = Arena::new();
    for _ in 0..ROUNDS {
        let node = Node::from_bincode_bytes(1, &node_bytes, &arena).unwrap();
        let edge = Edge::from_bincode_bytes(2, &edge_bytes, &arena).unwrap();
        let vector =
            HVector::from_bincode_bytes(&arena, Some(&vector_bytes), &1f64.to_ne_bytes(), 3)
                .unwrap();
        assert_eq!(node.to_bincode_bytes().unwrap(), node_bytes);
        assert_eq!(edge.to_bincode_bytes().unwrap(), edge_bytes);
        assert_eq!(vector.to_bincode_bytes().unwrap(), vector_bytes);
        blocks.string(node.get_property("content").unwrap());
        blocks.string(edge.get_property("content").unwrap());
        blocks.string(vector.get_property("content").unwrap());
    }
    assert_eq!(blocks.count(false), ROUNDS * 3);
    drop(arena);
    assert_eq!(blocks.count(false), 0);
    assert_eq!(blocks.count(true), 0);
}

#[test]
fn property_ownership_real_storage_reads_release_values_before_and_after_reopen() {
    let directory = tempfile::TempDir::new().unwrap();
    let properties = Some(BTreeMap::from([("content", text())]));
    let node_bytes = bincode::serialize(&("label", 1u8, &properties)).unwrap();
    let edge_bytes = bincode::serialize(&("label", 1u8, 1u128, 2u128, &properties)).unwrap();
    for reopening in 0..2 {
        let storage = HelixGraphStorage::new(
            directory.path().to_str().unwrap(),
            Config::default(),
            VersionInfo::default(),
        )
        .unwrap();
        if reopening == 0 {
            let mut transaction = storage.graph_env.write_txn().unwrap();
            storage
                .nodes_db
                .put(&mut transaction, &1, &node_bytes)
                .unwrap();
            storage
                .edges_db
                .put(&mut transaction, &3, &edge_bytes)
                .unwrap();
            transaction.commit().unwrap();
        }
        let mut blocks = Blocks::default();
        let mut arena = Arena::new();
        for _ in 0..ROUNDS {
            blocks.addresses.clear();
            let transaction = storage.graph_env.read_txn().unwrap();
            let node = storage.get_node(&transaction, &1, &arena).unwrap();
            let edge = storage.get_edge(&transaction, &3, &arena).unwrap();
            assert_eq!(node.to_bincode_bytes().unwrap(), node_bytes);
            assert_eq!(edge.to_bincode_bytes().unwrap(), edge_bytes);
            blocks.string(node.get_property("content").unwrap());
            blocks.string(edge.get_property("content").unwrap());
            assert_eq!(blocks.count(false), 2);
            drop(transaction);
            arena.reset();
            assert_eq!(blocks.count(false), 0);
        }
        assert_eq!(blocks.count(true), 0);
    }
}
