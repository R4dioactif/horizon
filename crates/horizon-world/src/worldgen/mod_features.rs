//! Feature types a mod registers (vanilla's `Feature` with its own codec, registered in
//! `FEATURE_TYPE`), handed over once at startup and looked up when feature JSON names one
//! (`{"type": "modid:boulder", ...}`). A decoded one is a node of the feature graph like a
//! vanilla feature: placed features, biome steps, selectors and `/place feature` all reach it,
//! and it writes through the same world the vanilla features write through. Like a mod's density
//! function it runs on the worldgen worker threads, so it keeps no mutable state and has no
//! `Host`.
use super::{
    feature::{FeatureError, FeatureWorld},
    feature_graph::FeatureExecutionError,
    placement::{PlacementContext, PlacementQueryError},
};
use crate::{heightmap::HeightmapType, registry::BlockRegistry, registry::BlockStateId};
use horizon_core::random::RandomSource;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// A feature type's engine side, as the executable's adapter sees it.
pub trait ModFeatureType: Send + Sync {
    /// One `{"type": "modid:name", ...}` object, as JSON text, into its feature, for worlds over
    /// `registry`; `Err` leaves the feature JSON that holds it undecoded.
    fn decode(&self, json: &str, registry: &BlockRegistry) -> Result<Arc<dyn ModFeature>, String>;
}

/// A decoded feature: `Feature.place`. A panic in it is not caught: it unwinds out of
/// decoration, to the worker's panic policy.
pub trait ModFeature: Send + Sync {
    /// Place at `origin`, answering whether it placed.
    fn place(
        &self,
        world: &mut dyn ModFeatureWorld,
        random: &mut dyn ModFeatureRandom,
        origin: [i32; 3],
    ) -> bool;
}

/// The world a mod feature places in. Once a read or write fails, reads answer `None` and
/// writes `false`; the failure is the feature's result.
pub trait ModFeatureWorld {
    fn block(&mut self, position: [i32; 3]) -> Option<BlockStateId>;
    /// `Feature.setBlock`: `setBlock` with flags 3.
    fn set_block(&mut self, position: [i32; 3], state: BlockStateId) -> bool;
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32>;
    fn seed(&mut self) -> i64;
    fn sea_level(&mut self) -> i32;
    fn min_y(&mut self) -> i32;
    fn max_y(&mut self) -> i32;
}

/// The placed feature's random, in vanilla's draws.
pub trait ModFeatureRandom {
    /// `nextInt(bound)`; 0 for a bound below 1.
    fn next_int_bound(&mut self, bound: i32) -> i32;
    fn next_long(&mut self) -> i64;
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn next_boolean(&mut self) -> bool;
}

/// The installed feature types, `modid:boulder` → type. Set once, before any world opens (the
/// executable hands the mods' registrations over).
pub type ModFeatureTypes = BTreeMap<String, Arc<dyn ModFeatureType>>;

static MOD_FEATURE_TYPES: OnceLock<ModFeatureTypes> = OnceLock::new();
static EMPTY: ModFeatureTypes = BTreeMap::new();

#[cfg(test)]
thread_local! {
    /// The types a test installs, in place of the process-wide table.
    static TEST_TYPES: std::cell::Cell<Option<&'static ModFeatureTypes>> =
        const { std::cell::Cell::new(None) };
}

/// Install the process-wide table once; a second installation keeps the first.
pub fn install_mod_feature_types(types: ModFeatureTypes) -> Result<(), ModFeatureTypes> {
    MOD_FEATURE_TYPES.set(types)
}

/// The installed feature types: empty until the executable installs the mods', and a test's own
/// while one is installed.
pub fn mod_feature_types() -> &'static ModFeatureTypes {
    #[cfg(test)]
    if let Some(types) = TEST_TYPES.get() {
        return types;
    }
    MOD_FEATURE_TYPES.get().unwrap_or(&EMPTY)
}

#[cfg(test)]
/// Runs `with` over a test's own types, as the feature decoder reads them.
pub(crate) fn with_test_types<T>(types: &ModFeatureTypes, with: impl FnOnce() -> T) -> T {
    let leaked: &'static ModFeatureTypes = Box::leak(Box::new(types.clone()));
    let prev = TEST_TYPES.replace(Some(leaked));
    let out = with();
    TEST_TYPES.set(prev);
    out
}

/// A decoded mod feature in the feature graph.
#[derive(Clone)]
pub struct ModFeatureDefinition {
    id: String,
    feature: Arc<dyn ModFeature>,
}
impl std::fmt::Debug for ModFeatureDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModFeatureDefinition")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
impl ModFeatureDefinition {
    /// The installed type `id`'s decoding of `json`, or `None` when no mod registered `id`.
    /// Vanilla's namespace is never a mod's.
    pub(super) fn decode(
        id: &str,
        json: &str,
        registry: Option<&BlockRegistry>,
    ) -> Option<Result<Self, super::DecodeError>> {
        if id.starts_with("minecraft:") {
            return None;
        }
        let ty = mod_feature_types().get(id)?;
        let Some(registry) = registry else {
            return Some(Err(super::DecodeError::Field("mod feature block bindings")));
        };
        Some(
            ty.decode(json, registry)
                .map(|feature| Self {
                    id: id.to_owned(),
                    feature,
                })
                .map_err(|e| super::DecodeError::Registry(format!("feature type {id}: {e}"))),
        )
    }
    /// `Feature.place` through `world`; the first failed read or write is the result.
    pub(super) fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let mut access = Access {
            world,
            failed: None,
        };
        let placed = self.feature.place(&mut access, &mut Draws(random), origin);
        match access.failed {
            Some(error) => Err(error),
            None => Ok(placed),
        }
    }
}

/// A generic feature world behind the object-safe [`ModFeatureWorld`].
struct Access<'a, W: FeatureWorld> {
    world: &'a mut W,
    failed: Option<FeatureExecutionError<W::Error>>,
}
impl<W: FeatureWorld> Access<'_, W> {
    fn world<T>(&mut self, result: Result<T, W::Error>) -> Option<T> {
        result
            .map_err(|e| self.fail(FeatureExecutionError::Basic(FeatureError::World(e))))
            .ok()
    }
    fn query<T>(&mut self, result: Result<T, PlacementQueryError>) -> Option<T> {
        result
            .map_err(|e| self.fail(FeatureExecutionError::Query(e)))
            .ok()
    }
    fn fail(&mut self, error: FeatureExecutionError<W::Error>) {
        self.failed.get_or_insert(error);
    }
}
impl<W: FeatureWorld + PlacementContext> ModFeatureWorld for Access<'_, W> {
    fn block(&mut self, position: [i32; 3]) -> Option<BlockStateId> {
        if self.failed.is_some() {
            return None;
        }
        let result = self.world.block(position);
        self.world(result)
    }
    fn set_block(&mut self, position: [i32; 3], state: BlockStateId) -> bool {
        if self.failed.is_some() {
            return false;
        }
        let result = self.world.set_block(position, state, 3);
        self.world(result).unwrap_or(false)
    }
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32> {
        if self.failed.is_some() {
            return None;
        }
        let result = self.world.height(kind, x, z);
        self.query(result)
    }
    fn seed(&mut self) -> i64 {
        let result = self.world.world_seed();
        self.query(result).unwrap_or(0)
    }
    fn sea_level(&mut self) -> i32 {
        let result = self.world.sea_level();
        self.query(result).unwrap_or(0)
    }
    fn min_y(&mut self) -> i32 {
        let result = self.world.min_y();
        self.query(result).unwrap_or(0)
    }
    fn max_y(&mut self) -> i32 {
        let result = self.world.max_y();
        self.query(result).unwrap_or(0)
    }
}

/// A generic random behind the object-safe [`ModFeatureRandom`].
struct Draws<'a, R: RandomSource>(&'a mut R);
impl<R: RandomSource> ModFeatureRandom for Draws<'_, R> {
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.0.next_int_bound(bound).unwrap_or(0)
    }
    fn next_long(&mut self) -> i64 {
        self.0.next_long()
    }
    fn next_float(&mut self) -> f32 {
        self.0.next_float()
    }
    fn next_double(&mut self) -> f64 {
        self.0.next_double()
    }
    fn next_boolean(&mut self) -> bool {
        self.0.next_boolean()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        anchor::WorldGenerationContext, block_feature::FeatureBlockBindings,
        feature_graph::PlacedFeatureDefinition,
    };
    use super::*;
    use horizon_core::random::LegacyRandom;
    use std::collections::BTreeSet;

    /// `{"type": "testmod:column", "height": h}`: h blocks of the registry's stone, from the
    /// heightmap's surface at the origin up, leaning by one draw of `nextInt(4)`.
    struct Column;
    struct Placed {
        stone: BlockStateId,
        height: i32,
    }
    impl ModFeatureType for Column {
        fn decode(
            &self,
            json: &str,
            registry: &BlockRegistry,
        ) -> Result<Arc<dyn ModFeature>, String> {
            let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
            Ok(Arc::new(Placed {
                stone: registry
                    .default_state("minecraft:stone")
                    .ok_or("no stone")?,
                height: value["height"].as_i64().ok_or("no height")? as i32,
            }))
        }
    }
    impl ModFeature for Placed {
        fn place(
            &self,
            world: &mut dyn ModFeatureWorld,
            random: &mut dyn ModFeatureRandom,
            [x, _, z]: [i32; 3],
        ) -> bool {
            let Some(ground) = world.height(HeightmapType::WorldSurfaceWg, x, z) else {
                return false;
            };
            let lean = random.next_int_bound(4);
            let mut placed = false;
            for dy in 0..self.height {
                let pos = [x + lean, ground + dy, z];
                if world.block(pos).is_some() {
                    placed |= world.set_block(pos, self.stone);
                }
            }
            placed
        }
    }

    fn registry() -> BlockRegistry {
        BlockRegistry::from_facts_json(
            br#"{"states":[["air",true,false,"","minecraft:air"],["air",true,false,"","minecraft:cave_air"],["air",true,false,"","minecraft:void_air"],["stone",false,false,"","minecraft:stone"]],"defaults":{"minecraft:air":0,"minecraft:cave_air":1,"minecraft:void_air":2,"minecraft:stone":3}}"#
                .as_slice(),
        )
        .unwrap()
    }

    /// A world of air with its surface at 64; reads at or above `fails_at_y` fail.
    struct World {
        writes: Vec<([i32; 3], BlockStateId, i32)>,
        fails_at_y: i32,
    }
    impl FeatureWorld for World {
        type Error = String;
        fn block(&mut self, position: [i32; 3]) -> Result<BlockStateId, String> {
            if position[1] >= self.fails_at_y {
                return Err(format!("no chunk at {position:?}"));
            }
            Ok(BlockStateId(0))
        }
        fn set_block(
            &mut self,
            position: [i32; 3],
            state: BlockStateId,
            flags: i32,
        ) -> Result<bool, String> {
            self.writes.push((position, state, flags));
            Ok(true)
        }
    }
    impl PlacementContext for World {
        fn generation(&self) -> WorldGenerationContext {
            WorldGenerationContext::new(-64, 384, 63)
        }
        fn min_y(&mut self) -> Result<i32, PlacementQueryError> {
            Ok(-64)
        }
        fn height(&mut self, _: HeightmapType, _: i32, _: i32) -> Result<i32, PlacementQueryError> {
            Ok(64)
        }
    }

    fn types() -> ModFeatureTypes {
        BTreeMap::from([(
            "testmod:column".to_owned(),
            Arc::new(Column) as Arc<dyn ModFeatureType>,
        )])
    }

    /// A placed feature whose `"type"` a registered mod type answers decodes into it, with the
    /// registry the feature JSON binds to, and places through the world the graph places in:
    /// `Feature.setBlock`'s flags, the placed feature's random, the world's heightmap.
    #[test]
    fn a_placed_feature_of_a_mod_type_places_by_the_mods_code() {
        let registry = registry();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let placed = with_test_types(&types(), || {
            PlacedFeatureDefinition::from_json_with_blocks(
                r#"{"feature":{"type":"testmod:column","height":2},"placement":[]}"#,
                &bindings,
            )
        })
        .unwrap();
        let mut world = World {
            writes: Vec::new(),
            fails_at_y: i32::MAX,
        };
        let mut random = LegacyRandom::new(5);
        let lean = LegacyRandom::new(5).next_int_bound(4).unwrap();
        // The vanilla feature blocks, which the mod feature doesn't use.
        let blocks = super::super::feature::FeatureBlocks {
            air: BlockStateId(0),
            stone: BlockStateId(3),
            cobblestone: BlockStateId(3),
            end_stone: BlockStateId(3),
            obsidian: BlockStateId(3),
        };
        let result = placed.place(&mut world, &mut random, [3, 90, -2], blocks);
        assert!(result.unwrap());
        let stone = BlockStateId(3);
        assert_eq!(
            world.writes,
            [
                ([3 + lean, 64, -2], stone, 3),
                ([3 + lean, 65, -2], stone, 3)
            ]
        );
    }

    /// With no type registered under the id, the feature JSON stays undecoded, as before; a
    /// mod's refusal comes back naming the type; a mod type is never asked for a vanilla id.
    #[test]
    fn unknown_refused_and_vanilla_ids_do_not_decode_as_mod_features() {
        let registry = registry();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let decode = |json: &str| {
            use super::super::feature_graph::FeatureDefinition;
            FeatureDefinition::from_json_with_blocks(json, &bindings)
        };
        assert!(decode(r#"{"type":"testmod:column","height":1}"#).is_err());
        let mut types = types();
        types.insert("minecraft:end_island".to_owned(), Arc::new(Column));
        with_test_types(&types, || {
            let refused = decode(r#"{"type":"testmod:column"}"#).unwrap_err();
            assert!(
                refused
                    .to_string()
                    .contains("feature type testmod:column: no height"),
                "{refused}"
            );
            assert!(matches!(
                decode(r#"{"type":"minecraft:end_island"}"#),
                Ok(super::super::feature_graph::FeatureDefinition::Basic(_))
            ));
        });
    }

    /// A read that fails ends the feature: later reads answer nothing, later writes are not
    /// made, and the placement's result is the world's error, as a vanilla feature's is.
    #[test]
    fn a_failed_read_is_the_features_error_and_stops_its_writes() {
        let registry = registry();
        let feature = Column
            .decode(r#"{"height":4}"#, &registry)
            .map(|feature| ModFeatureDefinition {
                id: "testmod:column".into(),
                feature,
            })
            .unwrap();
        let mut world = World {
            writes: Vec::new(),
            fails_at_y: 66,
        };
        let result = feature.place(&mut world, &mut LegacyRandom::new(5), [0, 0, 0]);
        assert!(
            matches!(
                result,
                Err(FeatureExecutionError::Basic(FeatureError::World(ref e))) if e.contains("66")
            ),
            "{result:?}"
        );
        assert_eq!(world.writes.len(), 2, "{:?}", world.writes);
    }
}
