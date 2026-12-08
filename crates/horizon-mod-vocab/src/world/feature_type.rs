//! Feature types a native mod registers: vanilla's `Feature` with its own codec, as
//! [`register_feature_type`](crate::Registrar::register_feature_type) hands it over once at
//! startup (the `FEATURE_TYPE` registry). A data pack feature with `"type": "modid:boulder"`
//! (`data/<ns>/worldgen/feature/`) then decodes by the mod's code, and every placed feature,
//! biome, selector and `/place feature` naming it places by the mod's code.
//!
//! There is no `Host` here: features place during chunk decoration on the worldgen worker
//! threads, many at once, so a type and its features keep no mutable state and see only the
//! small [`FeaturePlaceContext`] below. Everything around the feature stays the game's own: the
//! placed feature's modifiers, the biome's decoration steps and the feature seed.
use crate::{BlockKey, BlockMetadata, BlockState, HeightmapType, StructureRandom};
use std::sync::Arc;

/// A mod's feature type: vanilla's `MapCodec` of a `Feature`, which reads one
/// `{"type": "modid:name", ...}` object of feature JSON into a [`Feature`]. Implemented once,
/// kept by the game.
pub trait FeatureType: Send + Sync + 'static {
    /// The whole JSON object (its `type` field included) as text, asked each time worldgen data
    /// loads. An `Err` leaves every placed feature that names it unplaced, as an unknown feature
    /// type does, with the type's id and the message in the log.
    fn decode(&self, json: &str) -> Result<Arc<dyn Feature>, String>;
}

/// One decoded feature: vanilla's `Feature` with its config. It must keep no mutable state and
/// place deterministically: the same world seed, origin and draws give the same blocks on every
/// thread and every run. It must not panic: a panic is not caught and takes the game's crash
/// path, naming the mod and the type.
pub trait Feature: Send + Sync + 'static {
    /// `Feature.place`: place at `context.origin()`, answering whether it placed. Reads and writes
    /// go through `context`, whose writes reach the chunks being decorated (vanilla's
    /// `WorldGenRegion`: the centre chunk and the ring around it).
    fn place(&self, context: &mut dyn FeaturePlaceContext) -> bool;
}

/// What a [`Feature`] sees while it places: vanilla's `WorldGenLevel` around the origin, the
/// placed feature's random and the block metadata to build states from. A read or write that
/// fails (outside the decorated chunks) ends the feature: the remaining reads answer `None`, the
/// writes `false`, and the game reports the failure as it does a vanilla feature's.
pub trait FeaturePlaceContext {
    /// Immutable block metadata, safe to borrow on this worker; build states with
    /// [`BlockState::with`] and read their properties with [`BlockState::property`].
    fn metadata(&self) -> &dyn BlockMetadata;
    /// The position the placed feature's modifiers chose.
    fn origin(&self) -> [i32; 3];
    /// `WorldGenLevel.getSeed`.
    fn seed(&mut self) -> i64;
    /// The level's sea level.
    fn sea_level(&mut self) -> i32;
    /// The level's lowest block Y.
    fn min_y(&mut self) -> i32;
    /// The level's highest block Y.
    fn max_y(&mut self) -> i32;
    /// The placed feature's random (`RandomSource` of `Feature.place`), seeded by the game as
    /// vanilla seeds it for this feature in this chunk.
    fn random(&mut self) -> &mut dyn StructureRandom;
    /// The block's default state; resolve it once in `decode` or keep it, rather than per block.
    fn state(&self, block: BlockKey) -> BlockState;
    /// `BlockState.isAir`.
    fn is_air(&self, state: BlockState) -> bool;
    /// `WorldGenLevel.getBlockState`, or `None` once a read or write failed.
    fn block(&mut self, pos: [i32; 3]) -> Option<BlockState>;
    /// `Feature.setBlock` (`setBlock` with flags 3): write `state` at `pos`, answering whether it
    /// was written. A position the decorated chunks don't let it write is skipped, as vanilla's
    /// `WorldGenRegion.ensureCanWrite` skips it.
    fn set_block(&mut self, pos: [i32; 3], state: BlockState) -> bool;
    /// `WorldGenLevel.getHeight` of the heightmap kind at (x, z).
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32>;
}

/// A registered feature type.
pub(crate) struct FeatureTypeInfo {
    pub(crate) id: Box<str>,
    /// The `[mod] id` of the mod that registered it, for a crash report to name.
    pub(crate) mod_id: &'static str,
    pub(crate) feature_type: Arc<dyn FeatureType>,
}

/// Registered feature types for the hidden game integration boundary: each id, the `[mod] id`
/// of the mod that registered it, and its type.
// hidden: the game's startup adapter reads the registered types; mods declare them through the registrar.
#[doc(hidden)]
pub fn feature_type_declarations() -> Vec<(&'static str, &'static str, Arc<dyn FeatureType>)> {
    crate::parts::installed_feature_type_list()
        .iter()
        .map(|info| (&*info.id, info.mod_id, info.feature_type.clone()))
        .collect()
}
