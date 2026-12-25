use wgpu::{AccelerationStructureFlags, AccelerationStructureUpdateMode, BlasGeometries, BlasGeometrySizeDescriptors, BlasTriangleGeometrySizeDescriptor};

use super::{Bvh, glm};
use crate::model3d::pbr::util::data_buffer;

impl Bvh {
    pub(in crate::model3d::pbr::trace) fn acceleration(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<wgpu::Tlas> {
        let limits = device.limits();
        let instances = self.objects.len() as u32;
        if !device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) || instances == 0 || instances > limits.max_tlas_instance_count {
            return None;
        }
        let mut starts: Vec<_> = self.objects.iter().map(|obj| obj.first).collect();
        starts.sort_unstable();
        starts.dedup();
        starts.push(self.triangles.len() as u32);
        if starts.windows(2).any(|r| r[1] - r[0] > limits.max_blas_primitive_count) {
            return None;
        }
        let positions: Vec<_> = self.triangles.iter().flat_map(|t| [t.a, t.b, t.c]).collect();
        let vertices = data_buffer(device, queue, "Photo vertices", bytemuck::cast_slice(&positions), wgpu::BufferUsages::BLAS_INPUT);
        let flags = AccelerationStructureFlags::PREFER_FAST_TRACE;
        let update_mode = AccelerationStructureUpdateMode::Build;
        let sizes: Vec<_> = starts.windows(2).map(|r| BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3, vertex_count: (r[1] - r[0]) * 3,
            index_format: None, index_count: None, flags: wgpu::AccelerationStructureGeometryFlags::empty(),
        }).collect();
        let meshes: Vec<_> = sizes.iter().map(|size| device.create_blas(
            &wgpu::CreateBlasDescriptor { label: Some("Photo mesh"), flags, update_mode },
            BlasGeometrySizeDescriptors::Triangles { descriptors: vec![size.clone()] },
        )).collect();
        let builds: Vec<_> = meshes.iter().enumerate().map(|(i, blas)| wgpu::BlasBuildEntry {
            blas, geometry: BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size: &sizes[i], vertex_buffer: &vertices, first_vertex: starts[i] * 3, vertex_stride: 12,
                index_buffer: None, first_index: None, transform_buffer: None, transform_buffer_offset: None,
            }]),
        }).collect();
        let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor { label: Some("Photo assembly"), max_instances: instances, flags, update_mode });
        for (i, object) in self.objects.iter().enumerate() {
            let world = glm::inverse(&object.inverse);
            let transform = std::array::from_fn(|k| world[k % 4][k / 4]);
            let mesh = starts.binary_search(&object.first).expect("instance mesh");
            tlas[i] = Some(wgpu::TlasInstance::new(&meshes[mesh], transform, i as u32, 0xff));
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(&builds, [&tlas]);
        queue.submit([encoder.finish()]);
        Some(tlas)
    }
}
