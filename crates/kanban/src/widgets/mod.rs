pub mod above;
pub mod aside;
pub mod away;
pub mod bars;
pub mod below;
pub mod by_key;
pub mod carets;
pub mod lead;
pub mod carry;
pub mod color_picker;
pub mod controls;
pub mod cut;
pub mod floaters;
pub mod fx;
pub mod hold_scroll;
pub mod icon_picker;
pub mod live;
pub mod pile;
pub mod popup;
pub mod puffling;
pub mod right_click;
pub mod roll;
pub mod scroll;
pub mod split;
pub mod window;

/// Tells one value from another inside a widget's state.
fn hash(v: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}
