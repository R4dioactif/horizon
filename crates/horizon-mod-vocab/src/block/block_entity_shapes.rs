//! The outline and collision boxes a block entity publishes for its block.

/// The shapes a block entity publishes for its block (`BlockEntityRef::set_shapes`), for a block
/// whose content declares `shapes_from_block_entity`. Each box is `[min_x, min_y, min_z, max_x,
/// max_y, max_z]` in block units, relative to the block's own corner. Either list may be empty:
/// an empty `collision` collides with nothing, an empty `outline` can't be picked.
///
/// Checked when published, never clamped: every coordinate finite, `min <= max` on each axis, at
/// most [`BlockEntityShapes::MAX_BOXES`] boxes in each list. A box thinner than `1e-7` on an axis
/// is an empty box and is accepted. A box may lie outside the block's cell: collision finds it
/// only within one block of the cell, as vanilla's does, and the outline can be hit past the cell
/// once a ray has entered the block.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
#[derive(horizon_mod_api_macros::Wire)]
pub struct BlockEntityShapes {
    /// What the player picks and the outline drawn around it.
    pub outline: Vec<[f64; 6]>,
    /// What entities collide with.
    pub collision: Vec<[f64; 6]>,
}

impl BlockEntityShapes {
    /// The most boxes either list may hold.
    pub const MAX_BOXES: usize = 64;

    /// Shapes from an outline and a collision list.
    pub fn new(outline: Vec<[f64; 6]>, collision: Vec<[f64; 6]>) -> Self {
        Self { outline, collision }
    }
}

/// Why `BlockEntityRef::set_shapes` refused a block entity's shapes. `collision` says which list:
/// true for `collision`, false for `outline`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[derive(horizon_mod_api_macros::Wire)]
pub enum BlockEntityShapesError {
    /// The handle no longer names a loaded block entity in its level.
    Stale,
    /// The block entity's block doesn't declare `shapes_from_block_entity`, or the entity isn't a
    /// mod's.
    NotDeclared,
    /// A list holds more than `limit` boxes.
    TooManyBoxes {
        /// Which list: true for `collision`.
        collision: bool,
        /// Boxes in that list.
        count: u64,
        /// [`BlockEntityShapes::MAX_BOXES`].
        limit: u64,
    },
    /// A box has a coordinate that is NaN or infinite.
    NotFinite {
        /// Which list: true for `collision`.
        collision: bool,
        /// The box's index in that list.
        index: u64,
    },
    /// A box's minimum is above its maximum on an axis.
    InvertedBox {
        /// Which list: true for `collision`.
        collision: bool,
        /// The box's index in that list.
        index: u64,
    },
    /// The boxes are valid but the game could not build a shape from them.
    Unbuildable,
}

impl crate::NoBackend for BlockEntityShapesError {
    fn no_backend() -> Self {
        Self::Stale
    }
}
