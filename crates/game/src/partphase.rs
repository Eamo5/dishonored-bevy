//! A render phase of its own for meshes drawn once more with another program of their material's:
//! the phase's items and their batching, as Bevy's transparent phase has them (`bloom`, `distort`).

use bevy::core_pipeline::core_3d::TransparentSortingInfo3d;
use bevy::ecs::entity::EntityHash;
use bevy::ecs::system::{lifetimeless::SRes, SystemParamItem};
use bevy::math::FloatOrd;
use bevy::pbr::{MeshInputUniform, MeshUniform, RenderMeshInstances};
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::{IndirectParametersCpuMetadata, UntypedPhaseIndirectParametersBuffers};
use bevy::render::batching::{GetBatchData, GetFullBatchData};
use bevy::render::mesh::{allocator::MeshAllocator, RenderMesh};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{CachedRenderPipelinePhaseItem, DrawFunctionId, PhaseItem, PhaseItemExtraIndex, SortedPhaseItem};
use bevy::render::render_resource::CachedRenderPipelineId;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use indexmap::IndexMap;
use nonmax::NonMaxU32;
use std::marker::PhantomData;
use std::ops::Range;

/// A mesh drawn in a phase of its own (`M`: which), with a program of its material's (the bloom
/// parts, the distortion).
pub struct Part3d<M> {
    sorting_info: TransparentSortingInfo3d,
    distance: FloatOrd,
    entity: (Entity, MainEntity),
    pipeline: CachedRenderPipelineId,
    draw_function: DrawFunctionId,
    batch_range: Range<u32>,
    extra_index: PhaseItemExtraIndex,
    indexed: bool,
    phase: PhantomData<fn() -> M>,
}

impl<M> Part3d<M> {
    pub fn new(entity: (Entity, MainEntity), center: Vec3, pipeline: CachedRenderPipelineId, draw_function: DrawFunctionId, indexed: bool) -> Self {
        Part3d {
            sorting_info: TransparentSortingInfo3d::Sorted { mesh_center: center, depth_bias: 0.0 },
            distance: FloatOrd(0.0),
            entity,
            pipeline,
            draw_function,
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed,
            phase: PhantomData,
        }
    }
}

impl<M: 'static> PhaseItem for Part3d<M> {
    fn entity(&self) -> Entity {
        self.entity.0
    }
    fn main_entity(&self) -> MainEntity {
        self.entity.1
    }
    fn draw_function(&self) -> DrawFunctionId {
        self.draw_function
    }
    fn batch_range(&self) -> &Range<u32> {
        &self.batch_range
    }
    fn batch_range_mut(&mut self) -> &mut Range<u32> {
        &mut self.batch_range
    }
    fn extra_index(&self) -> PhaseItemExtraIndex {
        self.extra_index.clone()
    }
    fn batch_range_and_extra_index_mut(&mut self) -> (&mut Range<u32>, &mut PhaseItemExtraIndex) {
        (&mut self.batch_range, &mut self.extra_index)
    }
}

impl<M: 'static> SortedPhaseItem for Part3d<M> {
    type SortKey = FloatOrd;
    fn sort_key(&self) -> Self::SortKey {
        self.distance
    }
    fn sort(items: &mut IndexMap<(Entity, MainEntity), Self, EntityHash>) {
        items.sort_by_key(|_, i| i.distance);
    }
    fn recalculate_sort_keys(items: &mut IndexMap<(Entity, MainEntity), Self, EntityHash>, view: &ExtractedView) {
        let rangefinder = view.rangefinder3d();
        for item in items.values_mut() {
            item.distance = FloatOrd(item.sorting_info.sort_distance(&rangefinder));
        }
    }
    fn indexed(&self) -> bool {
        self.indexed
    }
}

impl<M: 'static> CachedRenderPipelinePhaseItem for Part3d<M> {
    fn cached_pipeline(&self) -> CachedRenderPipelineId {
        self.pipeline
    }
}

/// Its meshes' data, as Bevy's mesh pipeline has it.
pub struct PartBatch;

impl GetBatchData for PartBatch {
    type Param = (SRes<RenderMeshInstances>, SRes<RenderAssets<RenderMesh>>, SRes<MeshAllocator>);
    type BatchSetCompareData = AssetId<Mesh>;
    type BatchCompareData = ();
    type BufferData = MeshUniform;

    fn get_batch_data((mesh_instances, _, mesh_allocator): &SystemParamItem<Self::Param>, (_, main_entity): (Entity, MainEntity)) -> Option<(Self::BufferData, Option<(Self::BatchSetCompareData, Self::BatchCompareData)>)> {
        let RenderMeshInstances::CpuBuilding(ref mesh_instances) = **mesh_instances else { return None };
        let mi = mesh_instances.get(&main_entity)?;
        let first_vertex_index = mesh_allocator.mesh_vertex_slice(&mi.mesh_asset_id()).map(|s| s.range.start).unwrap_or(0);
        Some((MeshUniform::new(&mi.transforms, first_vertex_index, mi.material_bindings_index().slot, None, None, None, None), None))
    }
}

impl GetFullBatchData for PartBatch {
    type BufferInputData = MeshInputUniform;

    fn get_index_and_compare_data((mesh_instances, _, _): &SystemParamItem<Self::Param>, main_entity: MainEntity) -> Option<(NonMaxU32, Option<(Self::BatchSetCompareData, Self::BatchCompareData)>)> {
        let RenderMeshInstances::GpuBuilding(ref mesh_instances) = **mesh_instances else { return None };
        let mi = mesh_instances.get(&main_entity)?;
        Some((NonMaxU32::new(mi.gpu_specific.current_uniform_index())?, mi.should_batch().then_some((mi.mesh_asset_id(), ()))))
    }

    fn get_binned_batch_data((mesh_instances, _, mesh_allocator): &SystemParamItem<Self::Param>, main_entity: MainEntity) -> Option<Self::BufferData> {
        let RenderMeshInstances::CpuBuilding(ref mesh_instances) = **mesh_instances else { return None };
        let mi = mesh_instances.get(&main_entity)?;
        let first_vertex_index = mesh_allocator.mesh_vertex_slice(&mi.mesh_asset_id()).map(|s| s.range.start).unwrap_or(0);
        Some(MeshUniform::new(&mi.transforms, first_vertex_index, mi.material_bindings_index().slot, None, None, None, None))
    }

    fn write_batch_indirect_parameters_metadata(indexed: bool, base_output_index: u32, batch_set_index: Option<NonMaxU32>, buffers: &mut UntypedPhaseIndirectParametersBuffers, offset: u32) {
        let meta = IndirectParametersCpuMetadata { base_output_index, batch_set_index: batch_set_index.map(u32::from).unwrap_or(!0) };
        if indexed {
            buffers.indexed.set(offset, meta);
        } else {
            buffers.non_indexed.set(offset, meta);
        }
    }

    fn get_binned_index(_: &SystemParamItem<Self::Param>, _: MainEntity) -> Option<NonMaxU32> {
        None
    }
}
