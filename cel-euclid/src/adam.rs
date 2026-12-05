//! Optional Adam registration uses the same concrete aliases as CEL.
//!
//! Every alias in Euclid 0.22.14 implements `Default`: coordinates, sizes,
//! bounds and angles default to zero; transforms default to identity.

use crate::{Angle, Box2D, Point2D, Rect, Size2D, Transform2D, Vector2D};

/// Registers the seven exact geometry names with their Euclid defaults.
///
/// Registers zero points, vectors, sizes, rectangles, boxes and angles, and an
/// identity transform. Existing entries under these names follow
/// [`adam_lang::TypeRegistry::register`]'s replacement semantics.
///
/// # Errors
/// Rejects a geometry name conflicting with an existing zero-operand type function.
///
/// - Complexity: O(n) time and peak auxiliary space for existing registration
///   metadata area n and the fixed set of seven geometry types.
///
/// # Examples
/// ```
/// let mut registry = adam_lang::TypeRegistry::new();
/// cel_euclid::register_adam_types(&mut registry).unwrap();
/// assert!(registry.get("Point2D").unwrap().default_fn.is_some());
/// ```
pub fn register_adam_types(
    registry: &mut adam_lang::TypeRegistry,
) -> Result<(), cel_parser::type_functions::TypeFunctionError> {
    registry.register::<Point2D>("Point2D")?;
    registry.register::<Vector2D>("Vector2D")?;
    registry.register::<Size2D>("Size2D")?;
    registry.register::<Rect>("Rect")?;
    registry.register::<Box2D>("Box2D")?;
    registry.register::<Angle>("Angle")?;
    registry.register::<Transform2D>("Transform2D")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reports an existing incompatible zero-operand binding instead of silently shadowing it.
    #[test]
    fn geometry_registration_rejects_type_function_conflicts() {
        let mut registry = adam_lang::TypeRegistry::new();
        registry
            .register_type_function(
                "Point2D",
                &[],
                cel_parser::ResolvedLeafType::leaf::<bool>("bool").unwrap(),
            )
            .unwrap();
        assert!(register_adam_types(&mut registry).is_err());
    }

    /// Registers every alias with its exact identity and upstream-defined default.
    #[test]
    fn every_alias_has_its_euclid_default() {
        let mut registry = adam_lang::TypeRegistry::new();
        register_adam_types(&mut registry).unwrap();
        /// Checks one registration's concrete identity and independently specified default.
        macro_rules! check {
            ($ty:ty, $expected:expr) => {{
                let entry = registry.get(stringify!($ty)).unwrap();
                assert_eq!(entry.type_id, std::any::TypeId::of::<$ty>());
                let value = entry.default_fn.expect("Euclid implements Default")();
                assert_eq!(*value.downcast::<$ty>().unwrap(), $expected);
            }};
        }
        check!(Point2D, Point2D::new(0.0, 0.0));
        check!(Vector2D, Vector2D::new(0.0, 0.0));
        check!(Size2D, Size2D::new(0.0, 0.0));
        check!(Rect, Rect::new(Point2D::zero(), Size2D::zero()));
        check!(Box2D, Box2D::new(Point2D::zero(), Point2D::zero()));
        check!(Angle, Angle::radians(0.0));
        check!(Transform2D, Transform2D::identity());
    }
}
