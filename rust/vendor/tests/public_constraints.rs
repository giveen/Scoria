#[cfg(test)]
mod tests {
    use gpui::{WindowResizeConstraints, px, size};
    #[test]
    fn public_constraints_validate_and_round_before_backend_installation() {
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
