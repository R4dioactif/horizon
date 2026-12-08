//! Native feature type adapter: the mods' `FeatureType`s as the engine's.
use super::native_structure_types::engine_heightmap;
use super::native_worldgen::WorkerResources;
use horizon_client::crash::{ModCall, ModGuard, enter_native_mod};
use horizon_world::{
    registry::BlockRegistry,
    worldgen::mod_features::{
        ModFeature, ModFeatureRandom, ModFeatureType, ModFeatureTypes, ModFeatureWorld,
        install_mod_feature_types,
    },
};
use mod_api::{
    BlockKey, BlockMetadata, BlockState, Feature, FeaturePlaceContext, FeatureType, HeightmapType,
    StructureRandom,
};
use std::sync::Arc;

/// Who a call into a type's code belongs to: a panic in it is not caught and takes the game's
/// crash path, whose report names the mod, the method and the type.
#[derive(Clone, Copy)]
struct Owner {
    mod_id: &'static str,
    id: &'static str,
}
impl Owner {
    fn enter(self, hook: &'static str) -> ModGuard {
        enter_native_mod(ModCall {
            id: self.mod_id,
            hook,
            part: Some(self.id),
        })
    }
}

struct TypeAdapter {
    owner: Owner,
    feature_type: Arc<dyn FeatureType>,
}
impl ModFeatureType for TypeAdapter {
    fn decode(&self, json: &str, registry: &BlockRegistry) -> Result<Arc<dyn ModFeature>, String> {
        // The worker snapshot the registry's owner retained when its block definitions resolved.
        let worker = registry
            .mod_worker_resource
            .get()
            .cloned()
            .and_then(|resource| resource.downcast::<WorkerResources>().ok())
            .ok_or("the block registry has no mod block states")?;
        let feature = {
            let _call = self.owner.enter("decode");
            self.feature_type.decode(json)?
        };
        Ok(Arc::new(FeatureAdapter {
            owner: self.owner,
            worker,
            feature,
        }))
    }
}

struct FeatureAdapter {
    owner: Owner,
    worker: Arc<WorkerResources>,
    feature: Arc<dyn Feature>,
}
impl ModFeature for FeatureAdapter {
    fn place(
        &self,
        world: &mut dyn ModFeatureWorld,
        random: &mut dyn ModFeatureRandom,
        origin: [i32; 3],
    ) -> bool {
        let mut context = Placing {
            world,
            random: Draws(random),
            origin,
            worker: &self.worker,
        };
        let _call = self.owner.enter("place");
        self.feature.place(&mut context)
    }
}

/// The engine's feature random, as a [`StructureRandom`].
struct Draws<'a>(&'a mut dyn ModFeatureRandom);
impl StructureRandom for Draws<'_> {
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.0.next_int_bound(bound)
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

/// The engine's feature world, as a [`FeaturePlaceContext`].
struct Placing<'a> {
    world: &'a mut dyn ModFeatureWorld,
    random: Draws<'a>,
    origin: [i32; 3],
    worker: &'a WorkerResources,
}
impl FeaturePlaceContext for Placing<'_> {
    fn metadata(&self) -> &dyn BlockMetadata {
        self.worker.metadata
    }
    fn origin(&self) -> [i32; 3] {
        self.origin
    }
    fn seed(&mut self) -> i64 {
        self.world.seed()
    }
    fn sea_level(&mut self) -> i32 {
        self.world.sea_level()
    }
    fn min_y(&mut self) -> i32 {
        self.world.min_y()
    }
    fn max_y(&mut self) -> i32 {
        self.world.max_y()
    }
    fn random(&mut self) -> &mut dyn StructureRandom {
        &mut self.random
    }
    fn state(&self, block: BlockKey) -> BlockState {
        self.worker.state(block)
    }
    fn is_air(&self, state: BlockState) -> bool {
        self.worker.is_air(state)
    }
    fn block(&mut self, pos: [i32; 3]) -> Option<BlockState> {
        let state = self.world.block(pos)?;
        self.worker.index.to_api(state).ok()
    }
    fn set_block(&mut self, pos: [i32; 3], state: BlockState) -> bool {
        let Ok(state) = self.worker.index.to_engine(state) else {
            return false;
        };
        self.world.set_block(pos, state)
    }
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32> {
        self.world.height(engine_heightmap(kind), x, z)
    }
}

fn installed_feature_types() -> ModFeatureTypes {
    mod_api::__private::feature_type_declarations()
        .into_iter()
        .map(|(id, mod_id, feature_type)| {
            let adapter = TypeAdapter {
                owner: Owner { mod_id, id },
                feature_type,
            };
            (id.to_owned(), Arc::new(adapter) as Arc<dyn ModFeatureType>)
        })
        .collect()
}

/// Hand the feature types the mods registered to the engine, before any world opens.
pub(in crate::game) fn install() {
    if install_mod_feature_types(installed_feature_types()).is_err() {
        log::warn!("Mod feature types already installed; keeping the first table");
    }
}

#[cfg(test)]
#[path = "native_feature_types/tests.rs"]
mod tests;
