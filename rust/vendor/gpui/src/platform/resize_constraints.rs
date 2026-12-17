//! Scoria extension: validated logical client-size constraints. See rust/vendor/README.md.
use crate::{Pixels, Size};

/// Validated, integral logical client-size constraints for a native window.
///
/// Minimum components round up and maximum components round down. Zero means
/// no application constraint on either axis, as does an absent size. Backends
/// can retain required limits such as the renderer's maximum texture size.
/// All components must be
/// finite, nonnegative and representable by the platform's signed 32-bit size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowResizeConstraints {
    minimum: Size<i32>,
    maximum: Size<i32>,
}

impl WindowResizeConstraints {
    /// Validates a pair of minimum/maximum logical client sizes.
    pub fn new(
        minimum: Option<Size<Pixels>>,
        maximum: Option<Size<Pixels>>,
    ) -> anyhow::Result<Self> {
        fn dimension(value: Pixels, minimum: bool) -> anyhow::Result<i32> {
            let value = f64::from(f32::from(value));
            anyhow::ensure!(
                value.is_finite() && value >= 0.,
                "window size constraint must be finite and nonnegative"
            );
            let rounded = if minimum { value.ceil() } else { value.floor() };
            anyhow::ensure!(
                rounded <= f64::from(i32::MAX),
                "window size constraint exceeds the native size range"
            );
            // A positive maximum smaller than one cannot be represented as a
            // bounded positive native dimension. Zero would silently unbound it.
            anyhow::ensure!(
                minimum || value == 0. || rounded > 0.,
                "maximum window size constraint is smaller than one logical pixel"
            );
            Ok(rounded as i32)
        }
        fn dimensions(value: Option<Size<Pixels>>, minimum: bool) -> anyhow::Result<Size<i32>> {
            match value {
                Some(value) => Ok(Size {
                    width: dimension(value.width, minimum)?,
                    height: dimension(value.height, minimum)?,
                }),
                None => Ok(Size {
                    width: 0,
                    height: 0,
                }),
            }
        }
        let minimum = dimensions(minimum, true)?;
        let maximum = dimensions(maximum, false)?;
        anyhow::ensure!(
            maximum.width == 0 || minimum.width <= maximum.width,
            "minimum window width exceeds maximum width"
        );
        anyhow::ensure!(
            maximum.height == 0 || minimum.height <= maximum.height,
            "minimum window height exceeds maximum height"
        );
        Ok(Self { minimum, maximum })
    }

    /// Minimum width/height in logical pixels, with zero meaning unconstrained.
    pub fn minimum(&self) -> Size<i32> {
        self.minimum
    }

    /// Maximum width/height in logical pixels, with zero meaning unconstrained.
    pub fn maximum(&self) -> Size<i32> {
        self.maximum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{px, size};

    #[test]
    fn native_constraints_round_inward_and_preserve_unbounded_axes() {
        let limits = WindowResizeConstraints::new(
            Some(size(px(400.2), px(432.))),
            Some(size(px(999.8), px(0.))),
        )
        .unwrap();
        assert_eq!(limits.minimum(), size(401, 432));
        assert_eq!(limits.maximum(), size(999, 0));
        let free = WindowResizeConstraints::new(None, None).unwrap();
        assert_eq!(free.minimum(), size(0, 0));
        assert_eq!(free.maximum(), size(0, 0));
    }

    #[test]
    fn invalid_constraints_are_rejected_before_backend_dispatch() {
        for value in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.,
            i32::MAX as f32,
        ] {
            assert!(WindowResizeConstraints::new(Some(size(px(value), px(1.))), None).is_err());
            assert!(WindowResizeConstraints::new(None, Some(size(px(1.), px(value)))).is_err());
        }
        assert!(
            WindowResizeConstraints::new(
                Some(size(px(10.1), px(10.))),
                Some(size(px(10.9), px(20.)))
            )
            .is_err()
        );
        assert!(WindowResizeConstraints::new(None, Some(size(px(0.5), px(20.)))).is_err());
    }
}
