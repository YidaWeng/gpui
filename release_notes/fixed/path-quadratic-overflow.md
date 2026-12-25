gpui: `PathBuilder::build` no longer panics when a quadratic curve has a
finite control point larger than half of `f32::MAX`. Such paths now return an
error from `build` instead.
