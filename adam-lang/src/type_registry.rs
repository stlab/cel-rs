//! Type registry for adam-lang cell declarations.
//!
//! [`TypeRegistry`] maps DSL type-name strings to Rust types. Each registration
//! stores type-erased function pointers covering:
//! - `push_arg_fn` — registers a [`cel_runtime::DynSegment::push_arg`] op
//! - `add_cell_fn` — creates a sheet cell from a `Box<dyn Any>` value
//! - `add_source_fn` — creates a source-kind sheet cell (via [`Sheet::add_source`]) from a
//!   `Box<dyn Any>` value
//! - `call_dyn_fn` — an explicit checked host-call convenience for registered leaves
//! - `default_fn`  — constructs a default `Box<dyn Any>` (when `Default` is available)
//!
//! Declare supported nominal applications with [`TypeRegistry::register_type_function`].
//! Their ordered argument identities select concrete results independently of aliases;
//! registering an application does not register its result for cell storage.
//!
//! Persistent compound storage owns canonical values, not external tuple wrappers.
//! Sheet construction freezes complete descriptors and raw-frame adapters once;
//! the legacy external tuple helpers below are host-boundary utilities only.
//!
//! # Example
//!
//! ```rust
//! use adam_lang::TypeRegistry;
//! use std::any::TypeId;
//!
//! let reg = TypeRegistry::new();
//! assert_eq!(reg.get("f64").unwrap().type_id, TypeId::of::<f64>());
//! ```

use std::any::{Any, TypeId};
use std::collections::HashMap;

use adam_rs::{CellId, ConditionalId, MatchExpr, RelationshipId, Sheet};
use cel_parser::type_functions::{TypeFunctionError, TypeFunctionRegistry};
use cel_parser::{ResolvedLeafType, ResolvedType, TypeResolver};
use cel_runtime::DynSegment;

pub use cel_parser::TypeIdentity as TypeShape;

/// Registers a `push_arg<T>(index)` op on a segment.
///
/// - Complexity: follows [`DynSegment::push_arg`], including segment storage growth.
///
/// # Examples
///
/// See [`TypeEntry`] for selecting a concrete registration; [`TypeRegistry::get`]
/// retains the matching adapter and type identity together.
pub type PushArgFn = fn(&mut DynSegment, usize);

/// Adds a typed cell from a boxed value and returns its handle.
///
/// - Precondition: the box contains the exact registered concrete type.
/// - Complexity: follows [`Sheet::add_cell`].
///
/// # Examples
///
/// See [`TypeEntry`] for creating a cell through its selected registration.
pub type AddCellFn = fn(&mut Sheet, Box<dyn Any>) -> CellId;

/// Adds a typed source cell (via [`Sheet::add_source`]) from a boxed value and returns its
/// handle.
///
/// - Precondition: the box contains the exact registered concrete type.
/// - Complexity: follows [`Sheet::add_source`].
///
/// # Examples
///
/// See [`TypeEntry`] for creating a source through its selected registration.
pub type AddSourceFn = fn(&mut Sheet, Box<dyn Any>) -> CellId;

/// Executes a compiled segment with the supplied inputs and boxes the result.
///
/// - Complexity: follows dynamic segment evaluation and concrete result cloning.
///
/// # Errors
///
/// Reports rejected argument or result types and evaluation failures.
///
/// # Examples
///
/// See [`TypeEntry`] for calling a segment with the registered argument and result adapters.
pub type CallDynFn = fn(&mut DynSegment, &[&dyn Any]) -> anyhow::Result<Box<dyn Any>>;

/// Calls `Sheet::add_conditional` with the appropriate concrete type.
///
/// Each branch carries a single boxed key value and the `RelationshipId`s active for that
/// branch. The default is a list of `RelationshipId`s active when no branch key matches.
///
/// - Precondition: every boxed branch key contains the exact registered concrete type.
/// - Complexity: O(b + r) time and space for b branches and r relationship identifiers,
///   plus the sheet's conditional validation.
///
/// # Examples
///
/// See [`Sheet::add_conditional`] for branch activation and [`TypeRegistry::get`]
/// for selecting the erased key adapter.
pub type AddConditionalFn = fn(
    &mut Sheet,
    MatchExpr,
    Vec<(Box<dyn Any>, Vec<RelationshipId>)>,
    Vec<RelationshipId>,
) -> Result<ConditionalId, adam_rs::Error>;

/// Per-numeric-type support for a `RangeInclusive<T>`-typed filter expression, keyed by the
/// range's own `TypeId` — populated in [`TypeRegistry::new`] for exactly the primitives
/// `cel-parser`'s `..=` operator supports (`cel_parser::op_table`'s `RANGE_INCLUSIVE_SIGNATURES`).
#[allow(clippy::type_complexity)] // `clamp_fn`/`bounds_fn` are inherently multi-argument fn pointers.
#[derive(Clone)]
pub(crate) struct RangeEntry {
    /// `T`'s own `TypeId` — compared against a filtered cell's declared type by the caller.
    pub(crate) element_type_id: TypeId,
    /// Consumes an already evaluated range and clones the candidate or its nearest endpoint.
    ///
    /// - Precondition: the range is bound to this registered numeric type and the
    ///   candidate has `element_type_id`.
    pub(crate) clamp_fn: fn(cel_runtime::OwnedValue, &dyn Any) -> anyhow::Result<Box<dyn Any>>,
    /// Consumes an evaluated range and clones both inclusive endpoints.
    ///
    /// - Precondition: the result is bound to this registered numeric range type.
    pub(crate) bounds_fn:
        fn(cel_runtime::OwnedValue) -> anyhow::Result<(Box<dyn Any>, Box<dyn Any>)>,
}

/// Metadata for a single type registered in a [`TypeRegistry`].
///
/// Cell/source/conditional adapters require boxed values of `type_id`; callers establish
/// this before dispatch. Checked host calls report runtime mismatches. Erased equality
/// returns false if either operand has another concrete type.
///
/// # Examples
///
/// ```
/// let registry = adam_lang::TypeRegistry::new();
/// let entry = registry.get("i32").unwrap();
/// let mut sheet = adam_rs::Sheet::new();
/// let cell = (entry.add_cell_fn)(&mut sheet, Box::new(7i32));
/// assert_eq!(*sheet.read::<i32>(cell).unwrap(), 7);
/// assert!((entry.eq_dyn_fn)(&7i32, &7i32));
/// assert!(!(entry.eq_dyn_fn)(&"other", &"other"));
/// let source = (entry.add_source_fn)(&mut sheet, Box::new(8i32));
/// assert_eq!(*sheet.read::<i32>(source).unwrap(), 8);
/// let mut segment = cel_runtime::DynSegment::new::<()>();
/// (entry.push_arg_fn)(&mut segment, 0);
/// let result = (entry.call_dyn_fn)(&mut segment, &[&9i32]).unwrap();
/// assert_eq!(*result.downcast::<i32>().unwrap(), 9);
/// ```
#[derive(Clone)]
pub struct TypeEntry {
    /// Selects native recipe constructors monomorphized for this registered leaf.
    pub(crate) template: crate::composition::LeafAdapters,
    /// Moves an exactly bound canonical leaf into its concrete Adam storage.
    pub(crate) box_owned: unsafe fn(cel_runtime::OwnedValue) -> Box<dyn Any>,
    /// Runtime type identity.
    pub type_id: TypeId,
    /// Rust type name for error messages.
    pub type_name: &'static str,
    /// Registers a `push_arg<T>` op at the given argument index.
    pub push_arg_fn: PushArgFn,
    /// Creates a sheet cell from a `Box<dyn Any>` holding a `T`.
    pub add_cell_fn: AddCellFn,
    /// Creates a source-kind sheet cell (via [`Sheet::add_source`]) from a `Box<dyn Any>` holding
    /// a `T`.
    pub add_source_fn: AddSourceFn,
    /// Calls `DynSegment::call_dyn::<T>` and boxes the result.
    pub call_dyn_fn: CallDynFn,
    /// Compares registered values; returns false if either operand has another concrete type.
    pub eq_dyn_fn: fn(&dyn Any, &dyn Any) -> bool,
    /// Constructs a default `T` if the type implements `Default`; otherwise `None`.
    pub default_fn: Option<fn() -> Box<dyn Any>>,
    /// Calls `Sheet::add_conditional::<T>` with type-erased branch keys.
    pub add_conditional_fn: AddConditionalFn,
    /// Builds complete concrete leaf metadata with the registered capabilities.
    pub value_type_fn: fn() -> cel_runtime::value_type::ValueType,
}

/// Maps DSL type names to Rust types for adam-lang cell declarations.
///
/// Every registered concrete type remains reverse-reachable while at least one of its
/// names survives. Registering a new alias makes it the preferred reverse name;
/// replacing that alias selects a surviving name if one exists.
///
/// # Example
///
/// ```rust
/// use adam_lang::TypeRegistry;
///
/// let mut reg = TypeRegistry::new();
/// assert!(reg.get("i32").is_some());
/// assert!(reg.get("unknown").is_none());
/// ```
#[derive(Clone)]
pub struct TypeRegistry {
    by_name: HashMap<String, TypeEntry>,
    by_type_id: HashMap<TypeId, String>,
    range_inclusive: HashMap<TypeId, RangeEntry>,
    type_functions: TypeFunctionRegistry,
}

/// Appends a typed argument read using this registration's concrete leaf type.
///
/// - Complexity: follows [`DynSegment::push_arg`], including segment storage growth.
fn push_arg_impl<T: 'static + Clone>(segment: &mut DynSegment, index: usize) {
    segment.push_arg::<T>(index);
}

/// Moves a leaf whose exact identity was validated when preparing the adapter.
///
/// # Safety
/// `value` must have the complete representation `Leaf<T>`.
unsafe fn box_owned_impl<T: 'static>(value: cel_runtime::OwnedValue) -> Box<dyn Any> {
    Box::new(unsafe { value.into_typed_bound::<cel_runtime::Leaf<T>>() })
}

/// Calls `Sheet::add_conditional::<T>` from type-erased branch data.
///
/// - Precondition: each `Box<dyn Any>` in `branches` holds a value of type `T`.
fn add_conditional_impl<T: Any + Clone + PartialEq + 'static>(
    sheet: &mut Sheet,
    source: MatchExpr,
    branches: Vec<(Box<dyn Any>, Vec<RelationshipId>)>,
    default: Vec<RelationshipId>,
) -> Result<ConditionalId, adam_rs::Error> {
    debug_assert!(branches.iter().all(|(value, _)| value.is::<T>()));
    let typed_branches: Vec<(Vec<T>, Vec<RelationshipId>)> = branches
        .into_iter()
        .map(|(val, rel_ids)| {
            let v = *val
                .downcast::<T>()
                .expect("add_conditional_impl: type matches registration");
            (vec![v], rel_ids)
        })
        .collect();
    sheet.add_conditional::<T>(source, typed_branches, default)
}

/// Adds one cell whose boxed value has the registration's exact concrete type.
///
/// - Precondition: `value` contains `T`.
fn add_cell_impl<T: Any + Clone + PartialEq + 'static>(
    sheet: &mut Sheet,
    value: Box<dyn Any>,
) -> CellId {
    debug_assert!(value.is::<T>());
    let v = value
        .downcast::<T>()
        .expect("add_cell_impl: type matches registration");
    sheet.add_cell(*v)
}

/// Adds `value` to `sheet` as a source-kind cell (via [`Sheet::add_source`]), for
/// `TypeEntry::add_source_fn`.
///
/// - Precondition: `value` holds a `T` matching the registration that produced this fn pointer.
fn add_source_impl<T: Any + Clone + PartialEq + 'static>(
    sheet: &mut Sheet,
    value: Box<dyn Any>,
) -> CellId {
    debug_assert!(value.is::<T>());
    let v = value
        .downcast::<T>()
        .expect("add_source_impl: type matches registration");
    sheet.add_source(*v)
}

/// Compares concrete `T` values and returns false for either mismatched operand.
///
/// - Complexity: the concrete type's equality cost; no additional allocation.
fn eq_dyn_impl<T: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
    match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Executes the checked host-call boundary and boxes its concrete result.
///
/// # Errors
///
/// Reports rejected argument types, result types, or evaluation failures.
///
/// - Complexity: the segment's execution cost plus its result's clone cost.
fn call_dyn_impl<T: 'static + Clone>(
    seg: &mut DynSegment,
    inputs: &[&dyn Any],
) -> anyhow::Result<Box<dyn Any>> {
    Ok(Box::new(seg.call_dyn::<T>(inputs)?))
}

/// Builds complete leaf ownership and the capabilities required by Adam registration.
fn value_type_impl<T: Clone + PartialEq + std::fmt::Debug + 'static>()
-> cel_runtime::value_type::ValueType {
    use cel_runtime::value_type::{Leaf, ValueType};
    ValueType::cloneable_leaf::<T>()
        .with_equality::<Leaf<T>>()
        .expect("same registered leaf")
        .with_debug::<Leaf<T>>()
        .expect("same registered leaf")
}

/// Consumes a bound numeric range and clones the candidate or its nearest endpoint.
///
/// - Precondition: `result` is bound to `RangeInclusive<T>` and `value` contains `T`.
/// - Complexity: one value clone and at most two value comparisons.
fn range_clamp_impl<T: Clone + PartialOrd + 'static>(
    result: cel_runtime::OwnedValue,
    value: &dyn Any,
) -> anyhow::Result<Box<dyn Any>> {
    debug_assert!(value.is::<T>());
    // SAFETY: The registered range and cell descriptors are bound during preparation.
    let range =
        unsafe { result.into_typed_bound::<cel_runtime::Leaf<std::ops::RangeInclusive<T>>>() };
    let v = unsafe { &*std::ptr::from_ref(value).cast::<T>() };
    let clamped = if v < range.start() {
        range.start().clone()
    } else if v > range.end() {
        range.end().clone()
    } else {
        v.clone()
    };
    Ok(Box::new(clamped) as Box<dyn Any>)
}

/// Consumes a bound numeric range and clones both inclusive endpoints.
///
/// - Precondition: `result` is bound to `RangeInclusive<T>`.
/// - Complexity: two endpoint clones.
fn range_bounds_impl<T: Clone + 'static>(
    result: cel_runtime::OwnedValue,
) -> anyhow::Result<(Box<dyn Any>, Box<dyn Any>)> {
    // SAFETY: This callback is selected only after binding the exact range descriptor.
    let range =
        unsafe { result.into_typed_bound::<cel_runtime::Leaf<std::ops::RangeInclusive<T>>>() };
    Ok((
        Box::new(range.start().clone()) as Box<dyn Any>,
        Box::new(range.end().clone()) as Box<dyn Any>,
    ))
}

impl TypeRegistry {
    /// Iterates actual Adam leaf registrations without including type-function descriptors.
    ///
    /// - Complexity: O(n) traversal for n registered identities.
    pub(crate) fn cell_type_ids(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.by_type_id.keys().copied()
    }

    /// Copies registered aliases and capabilities into the data-only catalog.
    ///
    /// # Errors
    /// Rejects inconsistent catalog names or identities.
    /// - Complexity: O(n²) time and O(n) auxiliary space for registration metadata
    ///   area n, including names and retained type-function descriptors.
    pub(crate) fn register_checking_types(
        &self,
        builder: &mut cel_parser::checking::CheckingBuilder,
    ) -> Result<(), cel_parser::checking::MetadataError> {
        let mut registrations: Vec<_> = self.by_name.iter().collect();
        registrations.sort_unstable_by_key(|(name, _)| *name);
        for (name, entry) in registrations {
            let leaf = self.resolved_leaf(name, entry);
            builder.register_type(name, &leaf, false)?;
        }
        for name in self.by_type_id.values() {
            let entry = &self.by_name[name];
            let leaf = self.resolved_leaf(name, entry);
            builder.set_default_available(&leaf, entry.default_fn.is_some())?;
        }
        builder.register_type_functions(&self.type_functions)?;
        Ok(())
    }

    /// Registers a finite nominal application independently of argument spellings.
    ///
    /// This does not register its result for Adam cell storage.
    ///
    /// # Errors
    /// Rejects invalid names, incomplete descriptors, and conflicting results.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for new descriptor/name
    ///   area n and combined old/new retained descriptor area r.
    ///
    /// # Examples
    /// ```
    /// use adam_lang::TypeRegistry;
    /// use cel_parser::ResolvedLeafType;
    /// let mut types = TypeRegistry::new();
    /// types.register_type_function("Bounds", &[
    ///     ResolvedLeafType::leaf::<i32>("Integer").unwrap().into()
    /// ], ResolvedLeafType::leaf::<std::ops::Range<i32>>("Bounds").unwrap()).unwrap();
    /// assert!(types.type_functions().signatures().any(|signature| signature.name == "Bounds"));
    /// ```
    pub fn register_type_function(
        &mut self,
        name: &str,
        arguments: &[ResolvedType],
        result: ResolvedLeafType,
    ) -> Result<(), TypeFunctionError> {
        if arguments.is_empty()
            && self
                .by_name
                .get(name)
                .is_some_and(|alias| alias.type_id != result.type_id())
        {
            return Err(TypeFunctionError(
                "conflicting type alias and zero-operand type function".into(),
            ));
        }
        if cel_parser::resolve_builtin_named_type(name, arguments)
            .is_some_and(|builtin| builtin.type_id() != result.type_id())
        {
            return Err(TypeFunctionError(
                "conflicting builtin type-function result".into(),
            ));
        }
        self.type_functions.register(name, arguments, result)
    }

    /// Borrows builtin and application overloads with their effective nominal descriptors.
    ///
    /// # Examples
    /// See [`Self::register_type_function`].
    pub fn type_functions(&self) -> &TypeFunctionRegistry {
        &self.type_functions
    }

    /// Builds a CEL-facing resolver snapshot from this registry's registered leaf types.
    ///
    /// The returned resolver owns leaf aliases and finite type-function descriptors,
    /// keeping sheet construction and other Adam-specific function pointers out of
    /// `cel-parser`.
    ///
    /// - Complexity: O(n + a · d) time and O(n) result space for registration
    ///   metadata area n, a aliases, and largest effective diagnostic name size d.
    ///
    /// # Examples
    ///
    /// ```
    /// use cel_parser::TypeResolver;
    /// let registry = adam_lang::TypeRegistry::new();
    /// let snapshot = registry.cel_type_resolver();
    /// drop(registry);
    /// assert!(snapshot.resolve_named_type("i32", &[]).is_some());
    /// ```
    #[must_use]
    pub fn cel_type_resolver(&self) -> RegistryTypeResolver {
        let by_name = self
            .by_name
            .iter()
            .map(|(name, entry)| (name.clone(), self.resolved_leaf(name, entry)))
            .collect();
        RegistryTypeResolver {
            by_name,
            type_functions: self.type_functions.clone(),
        }
    }

    /// Creates a registry pre-populated with all built-in CEL/Rust primitive types.
    ///
    /// Registered types: `i8`, `i16`, `i32`, `i64`, `i128`, `isize`,
    /// `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `f32`, `f64`, `bool`, `String`.
    ///
    /// # Examples
    ///
    /// ```
    /// let registry = adam_lang::TypeRegistry::new();
    /// assert_eq!(registry.get("i32").unwrap().type_id, std::any::TypeId::of::<i32>());
    /// ```
    #[must_use]
    pub fn new() -> Self {
        let mut r = TypeRegistry {
            by_name: HashMap::new(),
            by_type_id: HashMap::new(),
            range_inclusive: HashMap::new(),
            type_functions: TypeFunctionRegistry::with_builtins(),
        };
        r.register::<i8>("i8").expect("builtin type registration");
        r.register::<i16>("i16").expect("builtin type registration");
        r.register::<i32>("i32").expect("builtin type registration");
        r.register::<i64>("i64").expect("builtin type registration");
        r.register::<i128>("i128")
            .expect("builtin type registration");
        r.register::<isize>("isize")
            .expect("builtin type registration");
        r.register::<u8>("u8").expect("builtin type registration");
        r.register::<u16>("u16").expect("builtin type registration");
        r.register::<u32>("u32").expect("builtin type registration");
        r.register::<u64>("u64").expect("builtin type registration");
        r.register::<u128>("u128")
            .expect("builtin type registration");
        r.register::<usize>("usize")
            .expect("builtin type registration");
        r.register::<f32>("f32").expect("builtin type registration");
        r.register::<f64>("f64").expect("builtin type registration");
        r.register::<bool>("bool")
            .expect("builtin type registration");
        r.register::<String>("String")
            .expect("builtin type registration");
        r.register_range_inclusive::<i8>();
        r.register_range_inclusive::<i16>();
        r.register_range_inclusive::<i32>();
        r.register_range_inclusive::<i64>();
        r.register_range_inclusive::<i128>();
        r.register_range_inclusive::<isize>();
        r.register_range_inclusive::<u8>();
        r.register_range_inclusive::<u16>();
        r.register_range_inclusive::<u32>();
        r.register_range_inclusive::<u64>();
        r.register_range_inclusive::<u128>();
        r.register_range_inclusive::<usize>();
        r.register_range_inclusive::<f32>();
        r.register_range_inclusive::<f64>();
        r
    }

    /// Registers `T` under `name` with default initialization support.
    ///
    /// - Postcondition: `self.get(name)` returns `Some(entry)` with `entry.default_fn.is_some()`.
    ///   Surviving aliases remain reachable by name and concrete type identity.
    /// # Errors
    /// Rejects a conflicting zero-operand type function or incompatible descriptor facts.
    ///
    /// - Complexity: O(n + r + k) time and peak auxiliary space for n aliases,
    ///   combined old/new retained descriptor area r, and copied or compared name bytes k.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use adam_lang::TypeRegistry;
    /// let mut reg = TypeRegistry::new();
    /// reg.register::<u64>("my_u64").unwrap();
    /// assert!(reg.get("my_u64").is_some());
    /// ```
    pub fn register<T: Any + PartialEq + Default + Clone + std::fmt::Debug + 'static>(
        &mut self,
        name: &str,
    ) -> Result<(), TypeFunctionError> {
        let type_id = TypeId::of::<T>();
        self.register_leaf_descriptor::<T>(name)?;
        self.remove_registration_name(name);
        self.by_name.insert(
            name.to_owned(),
            TypeEntry {
                template: crate::composition::LeafAdapters::of::<T>(),
                box_owned: box_owned_impl::<T>,
                type_id,
                type_name: std::any::type_name::<T>(),
                push_arg_fn: push_arg_impl::<T>,
                add_cell_fn: add_cell_impl::<T>,
                add_source_fn: add_source_impl::<T>,
                call_dyn_fn: call_dyn_impl::<T>,
                eq_dyn_fn: eq_dyn_impl::<T>,
                default_fn: Some(|| Box::new(T::default()) as Box<dyn Any>),
                add_conditional_fn: add_conditional_impl::<T>,
                value_type_fn: value_type_impl::<T>,
            },
        );
        self.by_type_id.insert(type_id, name.to_owned());
        Ok(())
    }

    /// Registers `T` under `name` without default initialization support.
    ///
    /// A cell declared as `cell x: T;` (no initializer) is a parse error for this type.
    ///
    /// - Postcondition: `self.get(name)` returns `Some(entry)` with `entry.default_fn.is_none()`.
    ///   Surviving aliases remain reachable by name and concrete type identity.
    /// # Errors
    /// Rejects a conflicting zero-operand type function or incompatible descriptor facts.
    ///
    /// - Complexity: O(n + r + k) time and peak auxiliary space for n aliases,
    ///   combined old/new retained descriptor area r, and copied or compared name bytes k.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use adam_lang::TypeRegistry;
    /// #[derive(PartialEq, Clone, Debug)]
    /// struct MyType(i32);
    /// let mut reg = TypeRegistry::new();
    /// reg.register_no_default::<MyType>("MyType").unwrap();
    /// let entry = reg.get("MyType").unwrap();
    /// assert!(entry.default_fn.is_none());
    /// ```
    pub fn register_no_default<T: Any + PartialEq + Clone + std::fmt::Debug + 'static>(
        &mut self,
        name: &str,
    ) -> Result<(), TypeFunctionError> {
        let type_id = TypeId::of::<T>();
        self.register_leaf_descriptor::<T>(name)?;
        self.remove_registration_name(name);
        self.by_name.insert(
            name.to_owned(),
            TypeEntry {
                template: crate::composition::LeafAdapters::of::<T>(),
                box_owned: box_owned_impl::<T>,
                type_id,
                type_name: std::any::type_name::<T>(),
                push_arg_fn: push_arg_impl::<T>,
                add_cell_fn: add_cell_impl::<T>,
                add_source_fn: add_source_impl::<T>,
                call_dyn_fn: call_dyn_impl::<T>,
                eq_dyn_fn: eq_dyn_impl::<T>,
                default_fn: None,
                add_conditional_fn: add_conditional_impl::<T>,
                value_type_fn: value_type_impl::<T>,
            },
        );
        self.by_type_id.insert(type_id, name.to_owned());
        Ok(())
    }

    /// Validates source-key compatibility and retains this leaf's executable descriptor.
    ///
    /// # Errors
    /// Rejects conflicting zero-operand results or incompatible descriptor facts.
    ///
    /// - Complexity: O(r + k) time and peak space for combined old/new retained
    ///   descriptor area r and name bytes k.
    fn register_leaf_descriptor<T: PartialEq + Clone + std::fmt::Debug + 'static>(
        &mut self,
        name: &str,
    ) -> Result<(), TypeFunctionError> {
        if self
            .type_functions
            .resolve(name, &[])
            .is_some_and(|result| result.type_id() != TypeId::of::<T>())
        {
            return Err(TypeFunctionError(
                "conflicting type alias and zero-operand type function".into(),
            ));
        }
        self.type_functions
            .register_descriptor(ResolvedLeafType::new(
                name.to_owned(),
                value_type_impl::<T>(),
            ))
    }

    /// Binds a registered alias to its effective nominal capabilities.
    ///
    /// - Complexity: O(k) time and result space for alias and retained diagnostic name bytes k.
    fn resolved_leaf(&self, name: &str, entry: &TypeEntry) -> ResolvedLeafType {
        ResolvedLeafType::new(
            name.to_owned(),
            self.type_functions
                .descriptor(entry.type_id)
                .expect("registered alias descriptor")
                .element_type()
                .clone(),
        )
    }

    /// Removes `name`, retaining reverse lookup through a surviving alias before replacement.
    ///
    /// - Complexity: O(n + k) time over n registrations and k inspected or copied
    ///   name bytes; O(k) space for a surviving name.
    fn remove_registration_name(&mut self, name: &str) {
        let Some(old) = self.by_name.remove(name) else {
            return;
        };
        let old_id = old.type_id;
        if self
            .by_type_id
            .get(&old_id)
            .is_none_or(|canonical| canonical != name)
        {
            return;
        }
        let remaining = self
            .by_name
            .iter()
            .find(|(_, entry)| entry.type_id == old_id)
            .map(|(alias, _)| alias.clone());
        if let Some(alias) = remaining {
            self.by_type_id.insert(old_id, alias);
        } else {
            self.by_type_id.remove(&old_id);
        }
    }

    /// Looks up a type entry by its DSL name.
    ///
    /// Returns `None` if `name` has not been registered.
    ///
    /// - Complexity: expected O(k) time in k name bytes and O(1) space.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use adam_lang::TypeRegistry;
    /// let reg = TypeRegistry::new();
    /// assert!(reg.get("f64").is_some());
    /// assert!(reg.get("nonexistent").is_none());
    /// ```
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&TypeEntry> {
        self.by_name.get(name)
    }

    /// Looks up a type entry by its `TypeId`.
    ///
    /// Returns `None` if no type with this `TypeId` has been registered.
    ///
    /// - Complexity: expected O(k) time in the selected registered name's k bytes and O(1) space.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use adam_lang::TypeRegistry;
    /// use std::any::TypeId;
    /// let reg = TypeRegistry::new();
    /// assert!(reg.entry_by_type_id(TypeId::of::<f64>()).is_some());
    /// assert!(reg.entry_by_type_id(TypeId::of::<Vec<u8>>()).is_none());
    /// ```
    #[must_use]
    pub fn entry_by_type_id(&self, type_id: TypeId) -> Option<&TypeEntry> {
        let name = self.by_type_id.get(&type_id)?;
        self.by_name.get(name)
    }

    /// Registers `RangeInclusive<T>` support for `T`, keyed by `RangeInclusive<T>`'s own
    /// `TypeId`. Private — only called from [`TypeRegistry::new`] for the fixed set of numeric
    /// primitives `cel-parser`'s `..=` operator supports; unlike [`TypeRegistry::register`], this
    /// is not part of the public API a host binary extends for its own custom types, since
    /// `RangeInclusive<T>` recognition is not extensible per-type in this codebase's current
    /// design.
    fn register_range_inclusive<T: Clone + PartialOrd + 'static>(&mut self) {
        self.range_inclusive.insert(
            TypeId::of::<std::ops::RangeInclusive<T>>(),
            RangeEntry {
                element_type_id: TypeId::of::<T>(),
                clamp_fn: range_clamp_impl::<T>,
                bounds_fn: range_bounds_impl::<T>,
            },
        );
    }

    /// Looks up `RangeInclusive<T>` support by the range's own `TypeId`.
    ///
    /// Returns `None` if `range_type_id` is not `RangeInclusive<T>` for any `T` this registry
    /// recognizes range support for (see [`TypeRegistry::new`]).
    #[allow(dead_code)] // Used by Task 4 (parser.rs)
    pub(crate) fn range_entry(&self, range_type_id: TypeId) -> Option<&RangeEntry> {
        self.range_inclusive.get(&range_type_id)
    }

    /// Resolves a parsed `type_expr` against this registry, recursively.
    ///
    /// # Errors
    /// Returns an unknown leaf name, malformed callable signature, or unrepresentable layout.
    /// Registered type functions select complete argument identities.
    ///
    /// - Complexity: O(n) in type nodes and registered-name bytes.
    ///
    /// # Examples
    /// ```
    /// let registry = adam_lang::TypeRegistry::new();
    /// let ty = cel_parser::CELParser::new(cel_parser::OpLookup::new())
    ///     .parse_type_expr_str("[(i32, [f64])]").unwrap();
    /// assert_eq!(registry.display_name(&registry.resolve(&ty).unwrap()), "[(i32, [f64])]");
    /// ```
    pub fn resolve(
        &self,
        expr: &cel_parser::TypeExpr,
    ) -> std::result::Result<TypeShape, (String, proc_macro2::Span)> {
        let resolved = expr
            .resolve(self)
            .map_err(|error| (error.message().to_string(), error.span()))?;
        self.shape_of(
            &resolved
                .into_value_type()
                .map_err(|error| (error.to_string(), expr.span().start))?,
        )
        .map_err(|error| (error, expr.span().start))
    }

    /// Returns the DSL name `type_id` was registered under, or `None` if it is unregistered.
    ///
    /// This is the name every diagnostic should use for a live value's type: a `TypeEntry`'s own
    /// `type_name` is the Rust type path (`alloc::string::String`), not the registered name.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use adam_lang::TypeRegistry;
    /// let reg = TypeRegistry::new();
    /// assert_eq!(reg.registered_name(std::any::TypeId::of::<String>()), Some("String"));
    /// assert_eq!(reg.registered_name(std::any::TypeId::of::<Vec<u8>>()), None);
    /// ```
    #[must_use]
    pub fn registered_name(&self, type_id: TypeId) -> Option<&str> {
        self.by_type_id.get(&type_id).map(String::as_str)
    }

    /// Formats `shape` recursively using registered leaf names, or `?` for unknown leaves.
    ///
    /// - Complexity: O(n + b) time for n shape nodes and b result bytes; O(b + d)
    ///   space including the result and recursion depth d.
    ///
    /// # Examples
    ///
    /// ```
    /// use adam_lang::{TypeRegistry, type_registry::TypeShape};
    /// let shape = TypeShape::Tuple(vec![TypeShape::Named(std::any::TypeId::of::<i32>())]);
    /// assert_eq!(TypeRegistry::new().display_name(&shape), "(i32,)");
    /// ```
    #[must_use]
    pub fn display_name(&self, shape: &TypeShape) -> String {
        let mut output = String::new();
        self.write_shape_name(&mut output, shape);
        output
    }

    /// Appends a shape name without cloning shapes or allocating intermediate names.
    ///
    /// - Complexity: O(n + b) amortized time and O(b + d) space for n nodes,
    ///   b appended bytes, and recursion depth d, including output growth.
    fn write_shape_name(&self, output: &mut String, shape: &TypeShape) {
        match shape {
            TypeShape::Named(type_id) => {
                output.push_str(self.registered_name(*type_id).unwrap_or("?"));
            }
            TypeShape::Tuple(elements) => self.write_tuple_name(output, elements),
            TypeShape::Array(element) => {
                output.push('[');
                self.write_shape_name(output, element);
                output.push(']');
            }
            TypeShape::Callable(parameters, result) => {
                output.push_str("Fn(");
                self.write_tuple_name(output, parameters);
                output.push_str(", ");
                self.write_shape_name(output, result);
                output.push(')');
            }
        }
    }

    /// Appends a tuple name, including the required terminal comma for one element.
    ///
    /// - Complexity: O(n + b) amortized time and O(b + d) space over n reachable
    ///   shape nodes, b appended bytes, and recursion depth d, including output growth.
    fn write_tuple_name(&self, output: &mut String, elements: &[TypeShape]) {
        output.push('(');
        // Emit each borrowed element directly into the shared output.
        for (index, element) in elements.iter().enumerate() {
            if index != 0 {
                output.push_str(", ");
            }
            self.write_shape_name(output, element);
        }
        if elements.len() == 1 {
            output.push(',');
        }
        output.push(')');
    }

    /// Builds one `AssociatedType` entry describing `shape`: a leaf's own registered layout for
    /// `TypeShape::Named`, or a nested tuple's own recursively-laid-out elements (via
    /// `cel_runtime::ValueType::tuple`) for `TypeShape::Tuple`.
    ///
    /// - Precondition: every leaf `TypeId` reachable from `shape` is registered.
    ///
    /// - Postcondition: the returned entry's `offset` is always 0; the caller
    ///   (`ValueType::tuple`) computes canonical tail-first sibling offsets.
    /// - Complexity: O(n) descriptor nodes and space, including recursive traversal.
    fn one_associated(&self, shape: &TypeShape) -> cel_runtime::AssociatedType {
        let value_type = match shape {
            TypeShape::Named(type_id) => {
                let entry = self
                    .entry_by_type_id(*type_id)
                    .expect("one_associated: type registered");
                (entry.value_type_fn)()
            }
            TypeShape::Tuple(elements) => cel_runtime::ValueType::tuple(
                elements.iter().map(|e| self.one_associated(e)).collect(),
            )
            .expect("registered tuple layout"),
            TypeShape::Array(element) => cel_runtime::ValueType::array(self.value_type(element)),
            TypeShape::Callable(parameters, result) => cel_runtime::ValueType::callable(
                parameters.iter().map(|p| self.value_type(p)).collect(),
                self.value_type(result),
            ),
        };
        cel_runtime::AssociatedType {
            offset: 0,
            value_type,
        }
    }

    /// Returns the canonical descriptor of a resolved shape.
    ///
    /// - Precondition: Every named leaf is registered.
    /// - Complexity: O(n) in shape nodes.
    pub(crate) fn value_type(&self, shape: &TypeShape) -> cel_runtime::ValueType {
        self.one_associated(shape).value_type
    }

    /// Checks every registered leaf and representable compound layout without evaluation.
    ///
    /// Callable signatures and empty arrays still require registered element leaves.
    /// # Errors
    /// Rejects unregistered leaves or unrepresentable tuple layouts.
    /// - Complexity: O(n) descriptor nodes and space.
    ///
    /// # Examples
    /// ```
    /// use adam_lang::{TypeRegistry, type_registry::TypeShape};
    /// let types = TypeRegistry::new();
    /// assert!(types.validate_shape(&TypeShape::Array(Box::new(
    ///     TypeShape::Named(std::any::TypeId::of::<i32>())
    /// ))).is_ok());
    /// ```
    pub fn validate_shape(&self, shape: &TypeShape) -> anyhow::Result<()> {
        self.checked_value_type(shape).map(|_| ())
    }

    /// Resolves a full descriptor while rejecting unknown leaves and invalid layouts.
    ///
    /// # Errors
    /// Rejects unregistered leaves and unrepresentable tuple layouts.
    /// - Complexity: O(n) descriptor nodes and space.
    pub(crate) fn checked_value_type(
        &self,
        shape: &TypeShape,
    ) -> anyhow::Result<cel_runtime::ValueType> {
        use cel_runtime::{AssociatedType, ValueType};
        Ok(match shape {
            TypeShape::Named(id) => {
                let entry = self
                    .entry_by_type_id(*id)
                    .ok_or_else(|| anyhow::anyhow!("unregistered shape leaf {id:?}"))?;
                (entry.value_type_fn)()
            }
            TypeShape::Tuple(fields) => ValueType::tuple(
                fields
                    .iter()
                    .map(|field| {
                        Ok(AssociatedType {
                            offset: 0,
                            value_type: self.checked_value_type(field)?,
                        })
                    })
                    .collect::<anyhow::Result<_>>()?,
            )?,
            TypeShape::Array(element) => ValueType::array(self.checked_value_type(element)?),
            TypeShape::Callable(parameters, result) => ValueType::callable(
                parameters
                    .iter()
                    .map(|p| self.checked_value_type(p))
                    .collect::<anyhow::Result<_>>()?,
                self.checked_value_type(result)?,
            ),
        })
    }

    /// Recovers structural identity without synthesizing aggregate Rust identities.
    ///
    /// # Errors
    /// Names an unregistered leaf, including leaves nested in a signature.
    /// - Complexity: O(n) in descriptor nodes.
    pub(crate) fn shape_of(&self, ty: &cel_runtime::ValueType) -> Result<TypeShape, String> {
        use cel_runtime::ValueKind;
        Ok(match ty.kind() {
            ValueKind::Leaf(id) => {
                if self.entry_by_type_id(*id).is_none() {
                    return Err(format!(
                        "cannot infer a type: unregistered type `{}`",
                        ty.type_name()
                    ));
                }
                TypeShape::Named(*id)
            }
            ValueKind::Array(element) => TypeShape::Array(Box::new(self.shape_of(element)?)),
            ValueKind::Tuple(fields) => TypeShape::Tuple(
                fields
                    .iter()
                    .map(|field| self.shape_of(&field.value_type))
                    .collect::<Result<_, _>>()?,
            ),
            ValueKind::Callable { parameters, result } => TypeShape::Callable(
                parameters
                    .iter()
                    .map(|p| self.shape_of(p))
                    .collect::<Result<_, _>>()?,
                Box::new(self.shape_of(result)?),
            ),
        })
    }

    /// Checks default availability without constructing any values.
    ///
    /// Arrays need no element defaults; tuple fields are checked in source order.
    /// # Errors
    /// Names the first missing leaf default or callable requiring an initializer.
    /// - Complexity: O(n) in constructed shape nodes.
    pub(crate) fn validate_default(&self, shape: &TypeShape) -> anyhow::Result<()> {
        match shape {
            TypeShape::Named(id) => {
                anyhow::ensure!(
                    self.entry_by_type_id(*id)
                        .expect("resolved leaf")
                        .default_fn
                        .is_some(),
                    "type `{}` has no default; provide `= ...`",
                    self.display_name(shape)
                );
            }
            TypeShape::Tuple(fields) => {
                for field in fields {
                    self.validate_default(field)?;
                }
            }
            TypeShape::Array(_) => {}
            TypeShape::Callable(_, _) => {
                anyhow::bail!("callable has no default; provide an initializer `= ...`")
            }
        }
        Ok(())
    }

    /// Emits recursive defaults, leaving arrays empty without constructing their elements.
    ///
    /// Cell builders preflight default availability and cell capabilities for the entire
    /// descriptor before calling this effectful emitter.
    ///
    /// # Errors
    /// Names the precise missing default leaf; callables require an initializer.
    /// - Complexity: O(n) in constructed shape nodes.
    pub(crate) fn emit_default(
        &self,
        shape: &TypeShape,
        body: &mut DynSegment,
    ) -> anyhow::Result<()> {
        let origin = body.current_stack_offset();
        match shape {
            TypeShape::Named(id) => {
                let entry = self.entry_by_type_id(*id).expect("resolved leaf");
                let default = entry.default_fn.ok_or_else(|| {
                    anyhow::anyhow!(
                        "type `{}` has no default; provide `= ...`",
                        self.display_name(shape)
                    )
                })?;
                body.just_external(self.value_type(shape), default())?;
            }
            TypeShape::Tuple(fields) => {
                for field in fields {
                    self.emit_default(field, body)?;
                }
                body.make_tuple(fields.len(), origin)?;
            }
            TypeShape::Array(element) => {
                body.make_typed_array(0, origin, self.value_type(element))?
            }
            TypeShape::Callable(_, _) => {
                anyhow::bail!("callable has no default; provide an initializer `= ...`")
            }
        }
        Ok(())
    }
}

/// A CEL-facing snapshot of leaf aliases and finite type-function overloads.
///
/// The metadata remains valid independently of later registry mutation or destruction.
///
/// # Examples
///
/// See [`TypeRegistry::cel_type_resolver`] for a snapshot used after registry destruction.
#[derive(Clone, Default)]
pub struct RegistryTypeResolver {
    by_name: HashMap<String, ResolvedLeafType>,
    type_functions: TypeFunctionRegistry,
}

impl TypeResolver for RegistryTypeResolver {
    /// Resolves registered plain or generic leaves, then CEL built-ins.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for argument/name area n
    ///   and retained/result diagnostic name bytes r.
    fn resolve_named_type(&self, name: &str, args: &[ResolvedType]) -> Option<ResolvedLeafType> {
        if args.is_empty()
            && let Some(leaf) = self.by_name.get(name)
        {
            return Some(leaf.clone());
        }
        self.type_functions
            .resolve(
                name,
                &args.iter().map(ResolvedType::identity).collect::<Vec<_>>(),
            )
            .or_else(|| cel_parser::resolve_builtin_named_type(name, args))
    }
}

impl TypeResolver for TypeRegistry {
    /// Resolves a leaf without allocating a complete registry snapshot.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for argument/name area n
    ///   and retained/result diagnostic name bytes r.
    fn resolve_named_type(&self, name: &str, args: &[ResolvedType]) -> Option<ResolvedLeafType> {
        if args.is_empty()
            && let Some(entry) = self.get(name)
        {
            return Some(self.resolved_leaf(name, entry));
        }
        self.type_functions
            .resolve(
                name,
                &args.iter().map(ResolvedType::identity).collect::<Vec<_>>(),
            )
            .or_else(|| cel_parser::resolve_builtin_named_type(name, args))
    }
}

impl Default for TypeRegistry {
    /// Returns `TypeRegistry::new()`.
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::Span;
    use std::any::TypeId;

    /// Rejects differing alias/zero-operand results in both orders without discarding valid bindings.
    #[test]
    fn zero_operand_alias_registration_conflicts() {
        for alias_first in [false, true] {
            for default in [false, true] {
                let mut types = TypeRegistry::new();
                if alias_first {
                    if default {
                        types.register::<i32>("Maker").unwrap();
                    } else {
                        types.register_no_default::<i32>("Maker").unwrap();
                    }
                    assert!(
                        types
                            .register_type_function(
                                "Maker",
                                &[],
                                ResolvedLeafType::leaf::<bool>("bool").unwrap()
                            )
                            .is_err()
                    );
                    types
                        .register_type_function(
                            "Maker",
                            &[],
                            ResolvedLeafType::leaf::<i32>("Alias").unwrap(),
                        )
                        .unwrap();
                } else {
                    types
                        .register_type_function(
                            "Maker",
                            &[],
                            ResolvedLeafType::leaf::<i32>("Alias").unwrap(),
                        )
                        .unwrap();
                    if default {
                        assert!(types.register::<bool>("Maker").is_err());
                        types.register::<i32>("Maker").unwrap();
                    } else {
                        assert!(types.register_no_default::<bool>("Maker").is_err());
                        types.register_no_default::<i32>("Maker").unwrap();
                    }
                }
                for resolver in [&types as &dyn TypeResolver, &types.cel_type_resolver()] {
                    assert_eq!(
                        resolver.resolve_named_type("Maker", &[]).unwrap().type_id(),
                        TypeId::of::<i32>()
                    );
                }
                assert_eq!(
                    types
                        .type_functions()
                        .resolve("Maker", &[])
                        .unwrap()
                        .type_id(),
                    TypeId::of::<i32>()
                );
            }
        }
    }

    /// Rejects builtin conflicts and preserves finite overloads in independent snapshots.
    #[test]
    fn type_function_registration_and_snapshot_contract() {
        let mut registry = TypeRegistry::new();
        let integer = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Integer").unwrap());
        let bounds = ResolvedLeafType::leaf::<std::ops::RangeInclusive<i32>>("Bounds").unwrap();
        assert!(
            registry
                .register_type_function(
                    "RangeInclusive",
                    std::slice::from_ref(&integer),
                    ResolvedLeafType::leaf::<bool>("bool").unwrap()
                )
                .is_err()
        );
        assert!(
            registry
                .register_type_function("Fn", &[], bounds.clone())
                .is_err()
        );
        registry
            .register_type_function("Bounds", std::slice::from_ref(&integer), bounds.clone())
            .unwrap();
        registry
            .register_type_function("Bounds", std::slice::from_ref(&integer), bounds.clone())
            .unwrap();
        assert!(
            registry
                .register_type_function(
                    "Bounds",
                    std::slice::from_ref(&integer),
                    ResolvedLeafType::leaf::<bool>("bool").unwrap()
                )
                .is_err()
        );
        let snapshot = registry.cel_type_resolver();
        let copied = registry.clone();
        registry
            .register_type_function("Empty", &[], bounds.clone())
            .unwrap();
        assert!(snapshot.resolve_named_type("Empty", &[]).is_none());
        assert!(copied.resolve_named_type("Empty", &[]).is_none());
        let alias: ResolvedType = ResolvedLeafType::leaf::<i32>("Alias").unwrap().into();
        for resolver in [&registry as &dyn TypeResolver, &copied, &snapshot] {
            assert_eq!(
                resolver.resolve_named_type("Bounds", std::slice::from_ref(&alias)),
                Some(bounds.clone())
            );
            assert!(resolver.resolve_named_type("Bounds", &[]).is_none());
            assert!(
                resolver
                    .resolve_named_type("Bounds", &[integer.clone(), integer.clone()])
                    .is_none()
            );
        }
    }

    /// Renders empty, singleton, array, callable, and unknown shapes with strict tuple syntax.
    #[test]
    fn display_name_covers_recursive_shape_variants() {
        let integer = TypeShape::Named(TypeId::of::<i32>());
        let cases = [
            (TypeShape::Tuple(vec![]), "()"),
            (TypeShape::Tuple(vec![integer.clone()]), "(i32,)"),
            (
                TypeShape::Array(Box::new(TypeShape::Tuple(vec![integer.clone()]))),
                "[(i32,)]",
            ),
            (
                TypeShape::Callable(vec![integer], Box::new(TypeShape::Tuple(vec![]))),
                "Fn((i32,), ())",
            ),
            (TypeShape::Named(TypeId::of::<Vec<i32>>()), "?"),
        ];
        let registry = TypeRegistry::new();
        for (shape, expected) in cases {
            assert_eq!(registry.display_name(&shape), expected);
        }
    }

    /// Constructs a zero-width expression range at the supplied span.
    fn point(span: Span) -> crate::ast::ExprSpan {
        crate::ast::ExprSpan {
            start: span,
            end: span,
        }
    }

    /// Registers the built-in integer under its concrete runtime type.
    #[test]
    fn new_registers_builtin_i32() {
        let reg = TypeRegistry::new();
        let entry = reg.get("i32").expect("i32 registered");
        assert_eq!(entry.type_id, TypeId::of::<i32>());
    }

    /// Installs complete factories while foreign concrete types are still known.
    #[test]
    fn complete_factory_registered_foreign_leaf_retains_capabilities() {
        use cel_runtime::{owned_value::OwnedValue, value_type::Leaf};
        let mut registry = TypeRegistry::new();
        registry.register::<std::path::PathBuf>("Path").unwrap();
        registry
            .register_no_default::<std::ops::RangeInclusive<i32>>("Bounds")
            .unwrap();
        let entry = registry.get("Path").unwrap();
        let descriptor = (entry.value_type_fn)();
        let owner = OwnedValue::new::<Leaf<std::path::PathBuf>>("example".into())
            .with_value_type(descriptor)
            .unwrap();
        assert!(owner.try_eq(&owner.try_clone().unwrap()).unwrap());
        assert_eq!(owner.try_debug().unwrap(), "\"example\"");
        for name in ["Path", "Bounds"] {
            let resolved = registry
                .cel_type_resolver()
                .resolve_named_type(name, &[])
                .unwrap();
            assert_eq!(resolved.type_name(), name);
            assert!(
                resolved
                    .complete_value_type()
                    .unwrap()
                    .same_shape(&(registry.get(name).unwrap().value_type_fn)())
            );
        }
    }

    /// Registers floating-point values with default construction.
    #[test]
    fn new_registers_builtin_f64_with_default() {
        let reg = TypeRegistry::new();
        let entry = reg.get("f64").expect("f64 registered");
        assert_eq!(entry.type_id, TypeId::of::<f64>());
        assert!(entry.default_fn.is_some(), "f64 must have a default");
    }

    /// Registers the built-in owned string type.
    #[test]
    fn new_registers_builtin_string() {
        let reg = TypeRegistry::new();
        let entry = reg.get("String").expect("String registered");
        assert_eq!(entry.type_id, TypeId::of::<String>());
    }

    /// Registers a custom name with its concrete type and default factory.
    #[test]
    fn register_custom_type_with_default() {
        let mut reg = TypeRegistry::new();
        reg.register::<u64>("my_u64").unwrap();
        let entry = reg.get("my_u64").expect("custom type registered");
        assert_eq!(entry.type_id, TypeId::of::<u64>());
        assert!(entry.default_fn.is_some());
    }

    /// Omits default construction when registering a non-defaultable leaf.
    #[test]
    fn register_no_default_has_no_default_fn() {
        /// Supplies a test leaf without a `Default` implementation.
        #[derive(PartialEq, Clone, Debug)]
        struct NoDefault(i32);

        let mut reg = TypeRegistry::new();
        reg.register_no_default::<NoDefault>("no_default").unwrap();
        let entry = reg.get("no_default").expect("registered");
        assert!(entry.default_fn.is_none());
    }

    /// Preserves a registered custom leaf's requested CEL name and type.
    #[test]
    fn cel_type_resolver_uses_registered_leaf_names() {
        /// Supplies a non-built-in leaf for name resolution.
        #[derive(PartialEq, Clone, Debug)]
        struct Custom(i32);

        let mut reg = TypeRegistry::new();
        reg.register_no_default::<Custom>("Custom").unwrap();

        let resolver = reg.cel_type_resolver();
        let leaf = resolver
            .resolve_named_type("Custom", &[])
            .expect("custom leaf registered");

        assert_eq!(leaf.type_id(), TypeId::of::<Custom>());
        assert_eq!(leaf.type_name(), "Custom");
    }

    /// Forwards a registered argument through dynamic segment invocation.
    #[test]
    fn push_arg_fn_drives_call_dyn() {
        use cel_runtime::DynSegment;
        use std::any::Any;

        let reg = TypeRegistry::new();
        let entry = reg.get("i32").unwrap();
        let mut seg = DynSegment::new::<()>();
        (entry.push_arg_fn)(&mut seg, 0);
        let x: i32 = 7;
        let result: i32 = seg.call_dyn(&[&x as &dyn Any]).unwrap();
        assert_eq!(result, 7);
    }

    /// Adds exactly one cell storing the supplied concrete value.
    #[test]
    fn add_cell_fn_creates_cell() {
        use adam_rs::Sheet;
        use std::any::Any;

        let reg = TypeRegistry::new();
        let entry = reg.get("f64").unwrap();
        let mut sheet = Sheet::new();
        let val: Box<dyn Any> = Box::new(42.14_f64);
        let cell_id = (entry.add_cell_fn)(&mut sheet, val);
        assert_eq!(sheet.cells().count(), 1);
        assert_eq!(*sheet.read::<f64>(cell_id).unwrap(), 42.14);
    }

    /// Boxes a dynamic call's concrete result without changing its value.
    #[test]
    fn call_dyn_fn_returns_boxed_result() {
        use cel_runtime::DynSegment;
        use std::any::Any;

        let reg = TypeRegistry::new();
        let entry = reg.get("i32").unwrap();
        let mut seg = DynSegment::new::<()>();
        (entry.push_arg_fn)(&mut seg, 0);
        let x: i32 = 99;
        let boxed = (entry.call_dyn_fn)(&mut seg, &[&x as &dyn Any]).unwrap();
        let result = boxed.downcast::<i32>().expect("i32");
        assert_eq!(*result, 99);
    }

    /// Resolves a registered leaf through its concrete `TypeId`.
    #[test]
    fn entry_by_type_id_roundtrip() {
        let reg = TypeRegistry::new();
        let entry = reg
            .entry_by_type_id(std::any::TypeId::of::<f64>())
            .expect("f64 registered");
        assert_eq!(entry.type_id, std::any::TypeId::of::<f64>());
    }

    /// Returns no entry for an unknown registered name.
    #[test]
    fn get_nonexistent_returns_none() {
        let reg = TypeRegistry::new();
        assert!(reg.get("nonexistent").is_none());
    }

    /// Returns no entry for an unregistered concrete type.
    #[test]
    fn entry_by_type_id_nonexistent_returns_none() {
        let reg = TypeRegistry::new();
        // Vec<u8> is not a registered built-in type.
        assert!(
            reg.entry_by_type_id(std::any::TypeId::of::<Vec<u8>>())
                .is_none()
        );
    }

    /// Removes reverse lookup when the replaced leaf has no surviving name.
    #[test]
    fn register_overwrite_removes_stale_type_id() {
        /// Identifies the defaultable leaf whose last name is replaced.
        #[derive(PartialEq, Clone, Default, Debug)]
        struct TypeA;
        /// Identifies the replacement defaultable leaf.
        #[derive(PartialEq, Clone, Default, Debug)]
        struct TypeB;

        let mut reg = TypeRegistry::new();
        reg.register::<TypeA>("alias").unwrap();
        reg.register::<TypeB>("alias").unwrap();

        // After overwriting, TypeA's TypeId must no longer be found.
        assert!(
            reg.entry_by_type_id(TypeId::of::<TypeA>()).is_none(),
            "stale TypeA mapping should have been removed"
        );
        // TypeB must be reachable by both name and TypeId.
        assert!(reg.entry_by_type_id(TypeId::of::<TypeB>()).is_some());
        assert_eq!(reg.get("alias").unwrap().type_id, TypeId::of::<TypeB>());
    }

    /// Removes obsolete reverse lookup when replacing a non-defaultable leaf.
    #[test]
    fn register_no_default_overwrite_removes_stale_type_id() {
        /// Identifies the leaf whose last name is replaced.
        #[derive(PartialEq, Clone, Debug)]
        struct TypeA;
        /// Identifies the replacement leaf.
        #[derive(PartialEq, Clone, Debug)]
        struct TypeB;

        let mut reg = TypeRegistry::new();
        reg.register_no_default::<TypeA>("alias").unwrap();
        reg.register_no_default::<TypeB>("alias").unwrap();

        assert!(
            reg.entry_by_type_id(TypeId::of::<TypeA>()).is_none(),
            "stale TypeA mapping should have been removed"
        );
        assert!(reg.entry_by_type_id(TypeId::of::<TypeB>()).is_some());
    }

    /// Registered leaves retain independent canonical clone, equality, and debug plans.
    #[test]
    fn registered_leaf_capabilities_operate_on_canonical_owners() {
        let reg = TypeRegistry::new();
        let entry = reg.get("i32").unwrap();
        let value = cel_runtime::OwnedValue::new::<cel_runtime::Leaf<i32>>(7)
            .with_value_type((entry.value_type_fn)())
            .unwrap();
        let cloned = value.try_clone().unwrap();
        assert!(value.try_eq(&cloned).unwrap());
        assert_eq!(cloned.try_debug().unwrap(), "7");
    }

    /// Resolves a named annotation to its registered concrete shape.
    #[test]
    fn resolve_named_type_expr_returns_the_matching_type_shape() {
        let reg = TypeRegistry::new();
        let expr = cel_parser::TypeExpr::Named {
            name: "i32".to_string(),
            args: Vec::new(),
            span: point(Span::call_site()),
        };
        let shape = reg.resolve(&expr).unwrap();
        assert_eq!(shape, TypeShape::Named(TypeId::of::<i32>()));
    }

    /// Reports an unknown named annotation.
    #[test]
    fn resolve_unknown_named_type_expr_is_an_error() {
        let reg = TypeRegistry::new();
        let expr = cel_parser::TypeExpr::Named {
            name: "bogus".to_string(),
            args: Vec::new(),
            span: point(Span::call_site()),
        };
        assert!(reg.resolve(&expr).is_err());
    }

    /// Resolves recursively nested tuple annotations.
    #[test]
    fn resolve_tuple_type_expr_returns_a_nested_type_shape() {
        let reg = TypeRegistry::new();
        let span = point(Span::call_site());
        let expr = cel_parser::TypeExpr::Tuple {
            elements: vec![
                cel_parser::TypeExpr::Named {
                    name: "i32".to_string(),
                    args: Vec::new(),
                    span,
                },
                cel_parser::TypeExpr::Tuple {
                    elements: vec![
                        cel_parser::TypeExpr::Named {
                            name: "f64".to_string(),
                            args: Vec::new(),
                            span,
                        },
                        cel_parser::TypeExpr::Named {
                            name: "String".to_string(),
                            args: Vec::new(),
                            span,
                        },
                    ],
                    span,
                },
            ],
            span,
        };
        let shape = reg.resolve(&expr).unwrap();
        assert_eq!(
            shape,
            TypeShape::Tuple(vec![
                TypeShape::Named(TypeId::of::<i32>()),
                TypeShape::Tuple(vec![
                    TypeShape::Named(TypeId::of::<f64>()),
                    TypeShape::Named(TypeId::of::<String>()),
                ]),
            ])
        );
    }

    /// Resolves structural arrays without registering their carrier.
    #[test]
    fn resolve_accepts_structural_array_cell_type() {
        let registry = TypeRegistry::new();
        let span = point(Span::call_site());
        let expr = cel_parser::TypeExpr::Array {
            element: Box::new(cel_parser::TypeExpr::Named {
                name: "i32".to_string(),
                args: Vec::new(),
                span,
            }),
            span,
        };
        assert_eq!(
            registry.resolve(&expr).unwrap(),
            TypeShape::Array(Box::new(TypeShape::Named(TypeId::of::<i32>())))
        );
    }

    /// Resolves a registered generic leaf annotation.
    #[test]
    fn resolve_accepts_registered_generic_leaf() {
        let mut registry = TypeRegistry::new();
        registry
            .register_no_default::<std::ops::RangeInclusive<f64>>("RangeInclusive(f64)")
            .unwrap();
        let span = point(Span::call_site());
        let expr = cel_parser::TypeExpr::Named {
            name: "RangeInclusive".to_string(),
            args: vec![cel_parser::TypeExpr::Named {
                name: "f64".to_string(),
                args: Vec::new(),
                span,
            }],
            span,
        };
        assert_eq!(
            registry.resolve(&expr).unwrap(),
            TypeShape::Named(TypeId::of::<std::ops::RangeInclusive<f64>>())
        );
    }

    /// Both resolvers retain requested names and concrete identities across alias orders.
    #[test]
    fn registered_aliases_preserve_requested_leaf_names() {
        for names in [["Integer", "i32"], ["i32", "Integer"]] {
            let mut registry = TypeRegistry::new();
            for name in names {
                registry.register::<i32>(name).unwrap();
            }
            let snapshot = registry.cel_type_resolver();
            for name in names {
                let direct = registry.resolve_named_type(name, &[]).unwrap();
                let copied = snapshot.resolve_named_type(name, &[]).unwrap();
                assert_eq!(direct.type_name(), name);
                assert_eq!(copied.type_name(), name);
                assert!(
                    direct
                        .complete_value_type()
                        .unwrap()
                        .same_shape(&cel_runtime::ValueType::leaf::<i32>())
                );
                assert!(
                    direct
                        .complete_value_type()
                        .unwrap()
                        .same_shape(copied.complete_value_type().unwrap())
                );
            }
        }
    }

    /// Alias spelling preserves explicit signatures inside recursive arguments.
    #[test]
    fn registered_aliases_preserve_recursive_generic_keys() {
        use std::ops::RangeInclusive;

        for alias_first in [false, true] {
            let mut registry = TypeRegistry::new();
            if alias_first {
                registry.register::<i32>("Integer").unwrap();
            }
            let names = [
                "Bounds(i32)",
                "Bounds(Integer)",
                "Bounds(Bounds(i32))",
                "Bounds([i32])",
                "Bounds((i32, [Integer]))",
                "Bounds((i32,))",
                "Bounds(Fn((), Integer))",
                "Bounds(Fn((Integer,), [i32]))",
                "Bounds(Fn((Integer, [i32]), ()))",
            ];
            for name in names {
                registry
                    .register_no_default::<RangeInclusive<i32>>(name)
                    .unwrap();
            }
            if !alias_first {
                registry.register::<i32>("Integer").unwrap();
            }
            let integer = ResolvedType::from(ResolvedLeafType::leaf::<i32>("i32").unwrap());
            let array = ResolvedType::Array {
                element: Box::new(integer.clone()),
            };
            let result = ResolvedLeafType::leaf::<RangeInclusive<i32>>("Bounds(i32)").unwrap();
            for argument in [
                integer.clone(),
                result.clone().into(),
                array.clone(),
                ResolvedType::Tuple {
                    elements: vec![integer.clone(), array.clone()],
                },
                ResolvedType::Tuple {
                    elements: vec![integer.clone()],
                },
                ResolvedType::Callable {
                    parameters: vec![],
                    result: Box::new(integer.clone()),
                },
                ResolvedType::Callable {
                    parameters: vec![integer.clone()],
                    result: Box::new(array.clone()),
                },
                ResolvedType::Callable {
                    parameters: vec![integer, array],
                    result: Box::new(ResolvedType::Tuple { elements: vec![] }),
                },
            ] {
                registry
                    .register_type_function("Bounds", &[argument], result.clone())
                    .unwrap();
            }
            let snapshot = registry.cel_type_resolver();
            for name in names {
                for source in [name.to_owned(), format!("[({name}, [Integer])]")] {
                    let expr = cel_parser::CELParser::new(cel_parser::OpLookup::new())
                        .parse_type_expr_str(&source)
                        .unwrap();
                    let copied = expr.resolve(&snapshot).unwrap().into_value_type().unwrap();
                    let direct = expr.resolve(&registry).unwrap();
                    let direct = direct.into_value_type().unwrap();
                    assert!(direct.same_shape(&copied), "{source}");
                    assert_eq!(
                        registry.resolve(&expr).unwrap(),
                        registry.shape_of(&copied).unwrap(),
                        "{source}"
                    );
                }
            }
            let missing = cel_parser::CELParser::new(cel_parser::OpLookup::new())
                .parse_type_expr_str("Bounds([bool])")
                .unwrap();
            let direct = missing.resolve(&registry).unwrap_err();
            let copied = missing.resolve(&snapshot).unwrap_err();
            assert_eq!(direct.message(), copied.message());
            assert!(direct.message().contains("unknown type `Bounds`"));
        }
    }

    /// Resolves built-in generic types through the CEL fallback.
    #[test]
    fn cel_type_resolver_falls_back_to_builtin_generics() {
        let registry = TypeRegistry::new();
        let resolver = registry.cel_type_resolver();
        let f64_leaf = resolver.resolve_named_type("f64", &[]).expect("f64");
        let resolved = resolver
            .resolve_named_type("RangeInclusive", &[ResolvedType::Scalar(f64_leaf)])
            .expect("RangeInclusive(f64) should resolve via the builtin fallback");
        assert_eq!(resolved.type_name(), "RangeInclusive(f64)");
    }

    /// Renders a recursive tuple shape with registered leaf names.
    #[test]
    fn display_name_formats_a_nested_tuple_shape() {
        let reg = TypeRegistry::new();
        let shape = TypeShape::Tuple(vec![
            TypeShape::Named(TypeId::of::<i32>()),
            TypeShape::Tuple(vec![
                TypeShape::Named(TypeId::of::<f64>()),
                TypeShape::Named(TypeId::of::<String>()),
            ]),
        ]);
        assert_eq!(reg.display_name(&shape), "(i32, (f64, String))");
    }

    /// Describes a flat tuple using its canonical runtime layout.
    #[test]
    fn canonical_descriptor_describes_a_flat_tuple() {
        let reg = TypeRegistry::new();
        let shape = TypeShape::Tuple(vec![
            TypeShape::Named(TypeId::of::<i32>()),
            TypeShape::Named(TypeId::of::<f64>()),
        ]);
        let descriptor = reg.value_type(&shape);
        let prototype = descriptor.tuple_elements().unwrap();
        assert_eq!(prototype.len(), 2);
        assert_eq!(prototype[0].value_type.type_id(), TypeId::of::<i32>());
        assert_eq!(prototype[1].value_type.type_id(), TypeId::of::<f64>());
        assert_eq!(prototype[0].offset, 8);
        assert_eq!(prototype[1].offset, 0);
    }

    /// Retains recursive element descriptors for a nested tuple.
    #[test]
    fn canonical_descriptor_describes_a_nested_tuple() {
        let reg = TypeRegistry::new();
        let shape = TypeShape::Tuple(vec![
            TypeShape::Named(TypeId::of::<i32>()),
            TypeShape::Tuple(vec![
                TypeShape::Named(TypeId::of::<i32>()),
                TypeShape::Named(TypeId::of::<i32>()),
            ]),
        ]);
        let descriptor = reg.value_type(&shape);
        let prototype = descriptor.tuple_elements().unwrap();
        assert_eq!(prototype.len(), 2);
        assert_eq!(
            prototype[1].value_type.type_id(),
            TypeId::of::<cel_runtime::CNil<()>>()
        );
        assert_eq!(
            prototype[1]
                .value_type
                .tuple_elements()
                .expect("nested tuple")
                .len(),
            2
        );
    }

    /// Compound defaults compose arrays and tuples, and reject leaves lacking defaults.
    #[test]
    fn canonical_defaults_compose_and_report_missing_leaf_defaults() {
        use cel_runtime::{ArrayOf, Cons, IntoRustTuple, Leaf, Nil};
        let parsed = crate::AdamParser::new(TypeRegistry::new(), cel_parser::OpLookup::new())
            .parse_str("sheet s { cell x: (i32, ([f64],)); }")
            .unwrap();
        /// Represents the recursive tuple and array default requested by the fixture.
        type Shape = Cons<Leaf<i32>, Cons<Cons<ArrayOf<Leaf<f64>>, Nil>, Nil>>;
        let (number, nested) = parsed
            .read_compound::<Shape>(parsed.cell_names["x"].0)
            .unwrap()
            .into_rust_tuple();
        assert_eq!(number, 0);
        assert!(nested.into_rust_tuple().0.is_empty());
        /// Supplies a leaf whose missing default must be diagnosed.
        #[derive(Clone, PartialEq, Debug)]
        struct NoDefault;
        let mut registry = TypeRegistry::new();
        registry
            .register_no_default::<NoDefault>("NoDefault")
            .unwrap();
        let error = crate::AdamParser::new(registry, cel_parser::OpLookup::new())
            .parse_str("sheet s { cell x: (NoDefault,); }")
            .err()
            .unwrap();
        assert!(error.to_string().contains("NoDefault"));
    }

    /// Compares equal concrete integers as equal through the erased adapter.
    #[test]
    fn eq_dyn_fn_compares_equal_i32_values_as_equal() {
        let reg = TypeRegistry::new();
        let entry = reg.get("i32").unwrap();
        let a: i32 = 7;
        let b: i32 = 7;
        assert!((entry.eq_dyn_fn)(&a, &b));
    }

    /// Compares unequal concrete integers as unequal through the erased adapter.
    #[test]
    fn eq_dyn_fn_compares_unequal_i32_values_as_unequal() {
        let reg = TypeRegistry::new();
        let entry = reg.get("i32").unwrap();
        let a: i32 = 7;
        let b: i32 = 8;
        assert!(!(entry.eq_dyn_fn)(&a, &b));
    }

    /// Supplies value equality for non-defaultable registered leaves.
    #[test]
    fn register_no_default_also_populates_eq_dyn_fn() {
        /// Supplies a non-defaultable leaf with value equality.
        #[derive(PartialEq, Clone, Debug)]
        struct NoDefault(i32);

        let mut reg = TypeRegistry::new();
        reg.register_no_default::<NoDefault>("NoDefault").unwrap();
        let entry = reg.get("NoDefault").unwrap();
        let a = NoDefault(1);
        let b = NoDefault(1);
        let c = NoDefault(2);
        assert!((entry.eq_dyn_fn)(&a, &b));
        assert!(!(entry.eq_dyn_fn)(&a, &c));
    }

    /// Associates a registered numeric range with its element type.
    #[test]
    fn range_entry_recognizes_a_registered_numeric_range_inclusive_type() {
        let reg = TypeRegistry::new();
        let entry = reg
            .range_entry(TypeId::of::<std::ops::RangeInclusive<i32>>())
            .expect("i32 range recognized");
        assert_eq!(entry.element_type_id, TypeId::of::<i32>());
    }

    /// Returns no range adapter for an ordinary scalar type.
    #[test]
    fn range_entry_returns_none_for_a_non_range_type() {
        let reg = TypeRegistry::new();
        assert!(reg.range_entry(TypeId::of::<i32>()).is_none());
    }

    /// Clamps an erased candidate to evaluated inclusive bounds.
    #[test]
    fn range_entry_clamp_fn_clamps_a_value_into_the_evaluated_bounds() {
        let reg = TypeRegistry::new();
        let entry = reg
            .range_entry(TypeId::of::<std::ops::RangeInclusive<i32>>())
            .unwrap();
        let mut segment = DynSegment::new::<()>();
        segment.push_arg::<i32>(1);
        segment.push_arg::<i32>(2);
        segment.op2(|a: i32, b: i32| a..=b).unwrap();
        let value = 500i32;
        let lo = 0i32;
        let hi = 100i32;
        let evaluated = segment.call_dyn_value(&[&value, &lo, &hi]).unwrap();
        let result = (entry.clamp_fn)(evaluated, &value).unwrap();
        assert_eq!(*result.downcast_ref::<i32>().unwrap(), 100);
    }

    /// Returns both evaluated inclusive bounds with their concrete values.
    #[test]
    fn range_entry_bounds_fn_returns_the_evaluated_bounds() {
        let reg = TypeRegistry::new();
        let entry = reg
            .range_entry(TypeId::of::<std::ops::RangeInclusive<i32>>())
            .unwrap();
        let mut segment = DynSegment::new::<()>();
        segment.push_arg::<i32>(1);
        segment.push_arg::<i32>(2);
        segment.op2(|a: i32, b: i32| a..=b).unwrap();
        let placeholder = 0i32;
        let lo = 0i32;
        let hi = 100i32;
        let evaluated = segment.call_dyn_value(&[&placeholder, &lo, &hi]).unwrap();
        let (lo_out, hi_out) = (entry.bounds_fn)(evaluated).unwrap();
        assert_eq!(*lo_out.downcast_ref::<i32>().unwrap(), 0);
        assert_eq!(*hi_out.downcast_ref::<i32>().unwrap(), 100);
    }
}
