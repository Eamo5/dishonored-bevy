//! UE3's distortion: translucent surfaces that bend what is seen through them (water, glass, hot
//! air, Windblast's and the blasts' waves). Each material with a `Distortion` input has, beside its
//! own, a shader that gives how far it moves the picture there
//! (`TDistortionMeshPixelShader<FDistortMeshAccumulatePolicy>`: up and right in red and green, down
//! and left in blue and alpha, 255ths). They are added up in a target of the scene's size, tested
//! against its depth; then the scene, its translucent surfaces on it, is drawn again moved by a
//! quarter of that (`FDistortionApplyScreenPixelShader`; where that would leave the screen, not at
//! all). The shafts, the bloom, the depth of field and the colour grading follow. The shaders run
//! translated (`Policy::Distort`), as the bloom parts' do. `DH_NO_DISTORT` turns it off,
//! `DH_SHOW_DISTORT` shows what is added up, `DH_DISTORT_LOG` how much of it.

use crate::partphase::{Part3d, PartBatch};
use crate::postfx::ArkGrade;
use crate::ue3mat::{Ue3Material, Ue3Programs};
use bevy::asset::embedded_asset;
use bevy::camera::Viewport;
use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
use bevy::core_pipeline::{schedule::Core3d, Core3dSystems, FullscreenShader};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    DrawMesh, MeshInputUniform, MeshPipeline, MeshPipelineKey, MeshPipelineSystems, MeshUniform, RenderMeshInstances, SetMaterialBindGroup, SetMeshBindGroup,
    SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup, ViewKeyCache,
};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::{batch_and_prepare_sorted_render_phase, BatchedInstanceBuffers};
use bevy::render::camera::ExtractedCamera;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{sort_phase_system, AddRenderCommand, DrawFunctions, SetItemPipeline, SortedRenderPhasePlugin, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{sampler, texture_2d};
use bevy::render::render_resource::{
    AsBindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent, BlendFactor, BlendOperation, BlendState,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction, Extent3d, Face, FilterMode, FragmentState, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    SpecializedMeshPipeline, SpecializedMeshPipelineError, SpecializedMeshPipelines, StoreOp, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, Msaa, RetainedViewEntity, ViewDepthTexture, ViewTarget};
use bevy::render::{Extract, Render, RenderApp, RenderDebugFlags, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;
use dhcook::ue3prog::Policy;

pub struct DistortPlugin;

impl Plugin for DistortPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var_os("DH_NO_DISTORT").is_some() {
            return;
        }
        embedded_asset!(app, "distort.wgsl");
        app.add_plugins((ExtractComponentPlugin::<DistortPart>::default(), SortedRenderPhasePlugin::<DistortPart3d, MeshPipeline>::new(RenderDebugFlags::default())))
            .add_systems(PostUpdate, mark_parts);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<SpecializedMeshPipelines<DistortPipeline>>()
            .init_resource::<DrawFunctions<DistortPart3d>>()
            .add_render_command::<DistortPart3d, DrawDistortPart>()
            .init_resource::<ViewSortedRenderPhases<DistortPart3d>>()
            .add_systems(RenderStartup, init_pipelines.after(MeshPipelineSystems))
            .add_systems(ExtractSchedule, extract_phases)
            .add_systems(
                Render,
                (
                    (prepare_pipelines, prepare_textures).in_set(RenderSystems::PrepareResources),
                    queue_parts.in_set(RenderSystems::QueueMeshes),
                    sort_phase_system::<DistortPart3d>.in_set(RenderSystems::PhaseSort),
                    batch_and_prepare_sorted_render_phase::<DistortPart3d, PartBatch>.in_set(RenderSystems::PrepareResources),
                ),
            )
            .add_systems(
                Core3d,
                draw
                    .in_set(Core3dSystems::PostProcess)
                    .after(bevy::core_pipeline::tonemapping::tonemapping)
                    .before(crate::lightshafts::draw_shafts)

                    .before(crate::dof::draw_dof)
                    .before(bevy::core_pipeline::fullscreen_material::fullscreen_material_system::<ArkGrade>),
            );
    }
}

/// A surface whose material bends the picture: its program for that (`Policy::Distort`) and how
/// its material draws it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DistortPart {
    program: u32,
    two_sided: bool,
    foreground: bool,
    foreground_world: bool,
}

impl bevy::render::sync_component::SyncComponent for DistortPart {
    type Target = DistortPart;
}

/// (in the render world while the surface is in view: what the views' culling left visible)
impl ExtractComponent for DistortPart {
    type QueryData = (&'static DistortPart, &'static ViewVisibility);
    type QueryFilter = ();
    type Out = DistortPart;

    fn extract_component((part, seen): bevy::ecs::query::QueryItem<'_, '_, Self::QueryData>) -> Option<DistortPart> {
        seen.get().then_some(*part)
    }
}

/// The surfaces drawn with such a material take their part (and lose it with another material).
#[allow(clippy::type_complexity)]
fn mark_parts(
    mut commands: Commands,
    materials: Res<Assets<Ue3Material>>,
    mut events: MessageReader<AssetEvent<Ue3Material>>,
    (mut programs, mut shaders): (ResMut<Ue3Programs>, ResMut<Assets<Shader>>),
    changed: Query<(Entity, &MeshMaterial3d<Ue3Material>, Option<&DistortPart>), Changed<MeshMaterial3d<Ue3Material>>>,
    surfaces: Query<(Entity, &MeshMaterial3d<Ue3Material>, Option<&DistortPart>)>,
) {
    let modified: HashSet<AssetId<Ue3Material>> = events.read().filter_map(|e| if let AssetEvent::Modified { id } = e { Some(*id) } else { None }).collect();
    let again = surfaces.iter().filter(|(_, m, _)| !modified.is_empty() && modified.contains(&m.0.id()));
    for (e, mat, had) in changed.iter().chain(again) {
        // (blended surfaces alone: the others hide what is behind them)
        let want = materials.get(&mat.0).filter(|m| !m.key.light_pass && m.key.blend >= 2).and_then(|m| {
            let program = programs.get(m.map, Policy::Distort, false, &mut shaders)?;
            Some(DistortPart { program, two_sided: m.key.two_sided, foreground: m.key.foreground, foreground_world: m.key.foreground_world })
        });
        match (want, had) {
            (Some(p), h) if h != Some(&p) => {
                commands.entity(e).try_insert(p);
            }
            (None, Some(_)) => {
                commands.entity(e).try_remove::<DistortPart>();
            }
            _ => {}
        }
    }
}

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

#[derive(Resource)]
struct DistortPipeline {
    mesh_pipeline: MeshPipeline,
    material_layout: BindGroupLayoutDescriptor,
}

#[derive(Resource)]
struct ApplyPipelines {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    shader: Handle<Shader>,
    fullscreen: FullscreenShader,
    by_format: HashMap<TextureFormat, CachedRenderPipelineId>,
}

fn init_pipelines(mut commands: Commands, mesh_pipeline: Res<MeshPipeline>, asset_server: Res<AssetServer>, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    commands.insert_resource(DistortPipeline { mesh_pipeline: mesh_pipeline.clone(), material_layout: Ue3Material::bind_group_layout_descriptor(&device) });
    let tex = || texture_2d(TextureSampleType::Float { filterable: true });
    commands.insert_resource(ApplyPipelines {
        layout: BindGroupLayoutDescriptor::new("distort_layout", &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (tex(), tex(), sampler(SamplerBindingType::Filtering)))),
        sampler: device.create_sampler(&SamplerDescriptor { mag_filter: FilterMode::Linear, min_filter: FilterMode::Linear, ..default() }),
        shader: asset_server.load("embedded://dishonored/distort.wgsl"),
        fullscreen: fullscreen.clone(),
        by_format: HashMap::default(),
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DistortKey {
    mesh: MeshPipelineKey,
    part: DistortPart,
}

impl SpecializedMeshPipeline for DistortPipeline {
    type Key = DistortKey;

    fn specialize(&self, key: Self::Key, layout: &MeshVertexBufferLayoutRef) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let mut desc = self.mesh_pipeline.specialize(key.mesh, layout)?;
        desc.label = Some("distort_part_pipeline".into());
        desc.layout.push(self.material_layout.clone());
        let shader = crate::ue3mat::program_shader(key.part.program).unwrap_or_default();
        let mut defs = vec![ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 3)];
        if key.part.foreground || key.part.foreground_world {
            defs.push("UE_FOREGROUND".into());
        }
        if key.part.foreground_world {
            defs.push("UE_FOREGROUND_WORLD".into());
        }
        desc.vertex.shader_defs.extend(defs.iter().cloned());
        desc.vertex.shader = shader.clone();
        desc.vertex.entry_point = Some("vertex".into());
        desc.vertex.buffers = vec![layout.0.get_layout(&crate::ue3mat::vertex_attributes(layout))?];
        desc.primitive.cull_mode = if key.part.two_sided { None } else { Some(Face::Back) };
        if let Some(f) = desc.fragment.as_mut() {
            f.shader_defs.extend(defs);
            f.shader = shader;
            f.entry_point = Some("fragment".into());
            // (one over another: their moves added)
            let add = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
            f.targets = vec![Some(ColorTargetState { format: FORMAT, blend: Some(BlendState { color: add, alpha: add }), write_mask: ColorWrites::ALL })];
        }
        if let Some(ds) = desc.depth_stencil.as_mut() {
            ds.format = CORE_3D_DEPTH_FORMAT;
            ds.depth_write_enabled = Some(false);
            ds.depth_compare = Some(CompareFunction::GreaterEqual);
        }
        Ok(desc)
    }
}

/// The phase the parts are drawn in.
struct Distort;
type DistortPart3d = Part3d<Distort>;

type DrawDistortPart = (SetItemPipeline, SetMeshViewBindGroup<0>, SetMeshViewBindingArrayBindGroup<1>, SetMeshBindGroup<2>, SetMaterialBindGroup<3>, DrawMesh);

/// The player's view (not the reflections' captures).
fn extract_phases(mut phases: ResMut<ViewSortedRenderPhases<DistortPart3d>>, cameras: Extract<Query<(Entity, &Camera), (With<Camera3d>, With<ArkGrade>)>>, mut live: Local<HashSet<RetainedViewEntity>>) {
    live.clear();
    for (e, camera) in &cameras {
        if !camera.is_active {
            continue;
        }
        let v = RetainedViewEntity::new(e.into(), None, 0);
        phases.prepare_for_new_frame(v);
        live.insert(v);
    }
    phases.retain(|v, _| live.contains(v));
}

#[allow(clippy::too_many_arguments)]
fn queue_parts(
    draw_functions: Res<DrawFunctions<DistortPart3d>>,
    mut pipelines: ResMut<SpecializedMeshPipelines<DistortPipeline>>,
    pipeline_cache: Res<PipelineCache>,
    pipeline: Option<Res<DistortPipeline>>,
    render_meshes: Res<RenderAssets<RenderMesh>>,
    render_mesh_instances: Res<RenderMeshInstances>,
    mut phases: ResMut<ViewSortedRenderPhases<DistortPart3d>>,
    views: Query<&ExtractedView>,
    view_key_cache: Res<ViewKeyCache>,
    parts: Query<(Entity, &MainEntity, &DistortPart)>,
    batched: Option<Res<BatchedInstanceBuffers<MeshUniform, MeshInputUniform>>>,
) {
    let Some(pipeline) = pipeline else { return };
    if parts.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawDistortPart>();
    for view in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else { continue };
        let Some(&view_key) = view_key_cache.get(&view.retained_view_entity) else { continue };
        for (render_entity, main_entity, part) in &parts {
            if crate::ue3mat::program_shader(part.program).is_none() {
                continue;
            }
            let Some(mi) = render_mesh_instances.render_mesh_queue_data(*main_entity) else { continue };
            let Some(mesh) = render_meshes.get(mi.mesh_asset_id()) else { continue };
            let key = DistortKey { mesh: view_key | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits()), part: *part };
            let id = match pipelines.specialize(&pipeline_cache, &pipeline, key, &mesh.layout) {
                Ok(id) => id,
                Err(e) => {
                    error!("distortion: {e}");
                    continue;
                }
            };
            let center = bevy::pbr::get_mesh_instance_world_from_local(*main_entity, mi.current_uniform_index, &render_mesh_instances, batched.as_deref()).transform_point3(mesh.aabb_center);
            phase.add_transient(Part3d::new((render_entity, *main_entity), center, id, draw, mesh.indexed()));
        }
    }
}

fn prepare_pipelines(mut pipelines: ResMut<ApplyPipelines>, pipeline_cache: Res<PipelineCache>, views: Query<&ExtractedView, With<ExtractedCamera>>) {
    for view in &views {
        let format = view.target_format;
        if pipelines.by_format.contains_key(&format) {
            continue;
        }
        let entry = if std::env::var_os("DH_SHOW_DISTORT").is_some() { "show" } else { "apply" };
        let id = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("distort_apply".into()),
            layout: vec![pipelines.layout.clone()],
            vertex: pipelines.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: pipelines.shader.clone(),
                entry_point: Some(entry.into()),
                targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        });
        pipelines.by_format.insert(format, id);
    }
}

/// What a view's surfaces add up in (multisampled as the scene is, and resolved).
#[derive(Component)]
struct DistortTextures {
    moves: CachedTexture,
    resolved: Option<CachedTexture>,
}

fn prepare_textures(
    mut commands: Commands,
    phases: Res<ViewSortedRenderPhases<DistortPart3d>>,
    mut cache: ResMut<TextureCache>,
    device: Res<RenderDevice>,
    views: Query<(Entity, &ExtractedView, &ExtractedCamera, &Msaa)>,
) {
    for (e, view, camera, msaa) in &views {
        // (none in view: none needed)
        if phases.get(&view.retained_view_entity).is_none_or(|p| p.items.is_empty()) {
            continue;
        }
        let Some(size) = camera.physical_target_size else { continue };
        let mut tex = |samples: u32, label: &'static str| {
            cache.get(
                &device,
                TextureDescriptor {
                    label: Some(label),
                    size: Extent3d { width: size.x.max(1), height: size.y.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: TextureDimension::D2,
                    format: FORMAT,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            )
        };
        let samples = msaa.samples();
        let moves = tex(samples, "distortion");
        let resolved = (samples > 1).then(|| tex(1, "distortion_resolved"));
        commands.entity(e).insert(DistortTextures { moves, resolved });
    }
}

pub(crate) fn draw(
    world: &World,
    view: ViewQuery<(&ExtractedCamera, &ExtractedView, &ViewTarget, &ViewDepthTexture, Option<&DistortTextures>)>,
    phases: Res<ViewSortedRenderPhases<DistortPart3d>>,
    apply: Res<ApplyPipelines>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (camera, extracted, target, depth, textures) = view.into_inner();
    let Some(phase) = phases.get(&extracted.retained_view_entity).filter(|p| !p.items.is_empty()) else { return };
    let (Some(textures), Some(pipeline)) = (textures, apply.by_format.get(&extracted.target_format).and_then(|id| pipeline_cache.get_render_pipeline(*id))) else { return };
    if std::env::var_os("DH_DISTORT_LOG").is_some() && rand::random::<f32>() < 0.02 {
        info!("distortion: {} parts", phase.items.len());
    }
    {
        let (view, resolve_target) = match &textures.resolved {
            Some(r) => (&textures.moves.default_view, Some(&*r.default_view)),
            None => (&textures.moves.default_view, None),
        };
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("distortion"),
            color_attachments: &[Some(RenderPassColorAttachment { view, depth_slice: None, resolve_target, ops: Operations { load: LoadOp::Clear(Default::default()), store: StoreOp::Store } })],
            depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(v) = camera.viewport.as_ref() {
            pass.set_camera_viewport(&Viewport { physical_position: v.physical_position, physical_size: v.physical_size, depth: v.depth.clone() });
        }
        if let Err(e) = phase.render(&mut pass, world, view_entity) {
            error!("distortion: {e:?}");
        }
    }
    let moves = textures.resolved.as_ref().unwrap_or(&textures.moves);
    let layout = pipeline_cache.get_bind_group_layout(&apply.layout);
    let out = target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group("distort_apply", &layout, &BindGroupEntries::sequential((out.source, &moves.default_view, &apply.sampler)));
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("distortion apply"),
        color_attachments: &[Some(RenderPassColorAttachment { view: out.destination, depth_slice: None, resolve_target: None, ops: Operations::default() })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_render_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}
