//! Concrete authoring of worldgen feature types.
use super::*;
use horizon_core::level_id::valid_level_id;

impl FeaturesRegistrar for PartRegistrar {
    fn add_feature_type(
        &mut self,
        name: &str,
        mut config: Vec<crate::DatapackField>,
        ty: Arc<dyn crate::FeatureType>,
    ) {
        let id = match self.owned_declaration_id(name) {
            Ok(id) => id,
            Err(reason) => {
                self.refused.push(reason);
                return;
            }
        };
        let schema = mod_vocab::canonicalize_datapack_defaults(&mut config).and_then(|()| {
            mod_vocab::__private::parts_installation::validate_datapack_schema(&config)
        });
        let refusal = if !valid_level_id(&id) {
            Some(format!(
                "{} registered feature type {id:?}, whose name must be lowercase letters, digits \
                 and _ . - with / between segments, none empty, `.` or `..`",
                self.mod_id
            ))
        } else if self.feature_types.iter().any(|t| *t.id == *id) {
            Some(format!(
                "{} registered feature type {id} twice",
                self.mod_id
            ))
        } else if let Err(error) = schema {
            Some(format!(
                "{} registered feature type {id} with an invalid config schema: {error:?}",
                self.mod_id
            ))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.refused.push(refusal);
            return;
        }
        self.feature_types.push(FeatureTypeInfo {
            id: id.into(),
            mod_id: self.mod_id,
            config: config.into(),
            feature_type: ty,
        });
    }
}
