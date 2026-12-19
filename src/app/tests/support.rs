//! Shared builders for worker runtime tests across `src/app/tests/` and `src/app/tests/reported/`.

use crate::{Rect, WorkspaceId};

pub(super) const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap()
}
