//! Shares real application registrations between the exporter and integration tests.
//!
//! Call [`application_environment`] explicitly in the host, then export its registry
//! and lookup. Importing the artifact never runs this module.
//!
//! # Examples
//! ```rust
//! # use application_environment::application_environment;
//! let host = application_environment();
//! assert_eq!(host.callback_count(), 0);
//! ```

use adam_lang::TypeRegistry;
use cel_parser::{
    OpLookup, OperationSignature, RecordField, RecordSchema, ResolvedLeafType, ResolvedType,
};
use cel_runtime::ValueType;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

thread_local! {
    /// Counts default factories on the calling thread.
    static DEFAULT_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// A nominal application value with an observable default factory.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, PartialEq)]
pub struct Widget(pub i32);

impl Default for Widget {
    /// Counts and creates the application's zero widget.
    fn default() -> Self {
        DEFAULT_CALLS.set(DEFAULT_CALLS.get() + 1);
        Self(0)
    }
}

/// A representation-identical but nominally distinct application value.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Other(pub i32);

/// A concrete generic host value, not a generic source type constructor.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handle<T>(pub T);

/// A value whose selected alias disables default construction.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strict(pub i32);

/// Sources accepted or rejected by both executing and imported-environment checking.
///
/// # Examples
/// See [`application_environment`].
pub const CONTRACT_CASES: &[(&str, bool)] = &[
    (
        "sheet app { cell x: Widget; cell a: WidgetAlias = widget(1); out y := a.value(); }",
        true,
    ),
    (
        "sheet app { cell x: Other = Other { value: 1 }; cell h: Handle(i32) = handle(1); }",
        true,
    ),
    (
        "sheet app { out x := nested(([widget(1)], (1,), |x: Widget| x)); }",
        true,
    ),
    ("sheet app { cell x: i32 = 1 filter 0..=10; }", true),
    ("sheet app { cell r = 0..10; }", false),
    (
        "sheet app { cell r: [Range(i32)] = []: [Range(i32)]; }",
        false,
    ),
    (
        "sheet app { cell x: i32 = widget(1).value() filter widget(_).value() require { widget(x).value() == x, valid; }; conditional widget(0).value() { 0 => {} _ => {} } }",
        true,
    ),
    ("sheet app { cell x: Widget = Other { value: 1 }; }", false),
    ("sheet app { cell x: OldDefault; }", false),
    ("sheet app { cell x: Handle(f64) = handle(1); }", false),
    ("sheet app { out x := Other { value: true }; }", false),
    ("sheet app { out x := Other {}; }", false),
    ("sheet app { out x := Other { unknown: 1 }; }", false),
    ("sheet app { out x := Other { value: 1 }.value(); }", false),
    (
        "sheet app { out x := nested(([widget(1)], (true,), |x: Widget| x)); }",
        false,
    ),
    ("sheet app { cell x: i32 filter 0.0..=1.0; }", false),
    (
        "sheet app { cell a: i32; cell b: i32; relationship { a := b; b := a; } }",
        true,
    ),
    (
        "sheet app { cell a: i32; cell b: i32; conditional widget(a).value() { 0 => { relationship { a := b; b := a; } } } }",
        false,
    ),
    (
        "sheet app { cell a: i32 filter _ + widget(a).value(); }",
        false,
    ),
];

/// Marks the widget constructor function.
#[derive(Clone)]
struct MakeWidget;
/// Marks the concrete handle constructor function.
#[derive(Clone)]
struct MakeHandle;
/// Marks the compound-consuming function.
#[derive(Clone)]
struct Nested;

/// Owns executable registrations and their callback instrumentation.
///
/// # Examples
/// See the [module example](self).
pub struct ApplicationEnvironment {
    /// The effective application type registry.
    pub types: TypeRegistry,
    /// The effective executable operation registry.
    pub lookup: OpLookup,
    calls: Arc<AtomicUsize>,
}

impl ApplicationEnvironment {
    /// Returns the emitter, operation, record, and current-thread default callback count.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn callback_count(&self) -> usize {
        self.calls.load(Ordering::Relaxed) + DEFAULT_CALLS.get()
    }
}

/// Describes a genuine concrete runtime leaf.
fn leaf<T: Clone + PartialEq + std::fmt::Debug + 'static>(name: &'static str) -> ResolvedType {
    ResolvedLeafType::new(name, ValueType::leaf::<T>()).into()
}

/// Registers the application's nominal, record, member, generic, and compound contracts.
///
/// No callback executes during registration. `OldDefault` and `Strict` name the
/// same leaf; its effective selected registration has no default.
///
/// - Complexity: Registry and operation registration costs for a fixed-size fixture.
///
/// # Examples
/// See the [module example](self).
pub fn application_environment() -> ApplicationEnvironment {
    let mut types = TypeRegistry::new();
    types.register::<Widget>("Widget").unwrap();
    types.register::<Widget>("WidgetAlias").unwrap();
    types.register::<Other>("Other").unwrap();
    types.register::<Handle<i32>>("Handle(i32)").unwrap();
    types
        .register_type_function(
            "Handle",
            &[ResolvedLeafType::leaf::<i32>("i32").unwrap().into()],
            ResolvedLeafType::leaf::<Handle<i32>>("Handle(i32)").unwrap(),
        )
        .unwrap();
    types.register::<Strict>("OldDefault").unwrap();
    types.register_no_default::<Strict>("Strict").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut lookup = OpLookup::new();
    lookup.register_function("widget", MakeWidget).unwrap();
    lookup.register_function("handle", MakeHandle).unwrap();
    lookup.register_function("nested", Nested).unwrap();
    let count = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "widget",
            operands: vec![leaf::<i32>("i32")],
            result: leaf::<Widget>("Widget"),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let count = count.clone();
                segment.op1(move |value: i32| {
                    count.fetch_add(1, Ordering::Relaxed);
                    Widget(value)
                })
            }),
        })
        .unwrap();
    let count = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "handle",
            operands: vec![leaf::<i32>("i32")],
            result: leaf::<Handle<i32>>("Handle(i32)"),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let count = count.clone();
                segment.op1(move |value: i32| {
                    count.fetch_add(1, Ordering::Relaxed);
                    Handle(value)
                })
            }),
        })
        .unwrap();
    let count = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "value",
            operands: vec![leaf::<Widget>("Widget")],
            result: leaf::<i32>("i32"),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let count = count.clone();
                segment.op1(move |value: Widget| {
                    count.fetch_add(1, Ordering::Relaxed);
                    value.0
                })
            }),
        })
        .unwrap();
    let compound = ResolvedType::Tuple {
        elements: vec![
            ResolvedType::Array {
                element: Box::new(leaf::<Widget>("Widget")),
            },
            ResolvedType::Tuple {
                elements: vec![leaf::<i32>("i32")],
            },
            ResolvedType::Callable {
                parameters: vec![leaf::<Widget>("Widget")],
                result: Box::new(leaf::<Widget>("Widget")),
            },
        ],
    };
    let count = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "nested",
            operands: vec![compound],
            result: leaf::<i32>("i32"),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                segment.drop_value()?;
                let count = count.clone();
                segment.op0(move || {
                    count.fetch_add(1, Ordering::Relaxed);
                    0i32
                });
                Ok(())
            }),
        })
        .unwrap();
    let count = calls.clone();
    lookup
        .register_record(RecordSchema {
            ty: ResolvedLeafType::new("Other", ValueType::leaf::<Other>()),
            fields: vec![RecordField {
                name: "value",
                ty: leaf::<i32>("i32"),
            }],
            emit: Box::new(move |segment, _, _, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let count = count.clone();
                segment.op1(move |value: i32| {
                    count.fetch_add(1, Ordering::Relaxed);
                    Other(value)
                })
            }),
        })
        .unwrap();
    ApplicationEnvironment {
        types,
        lookup,
        calls,
    }
}
