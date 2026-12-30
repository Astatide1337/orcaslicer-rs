//! Write a 512 x 512 top-down RGBA frame for oracle/gcode_viewer/image.sh.
use orca_gcode_viewer::{Preview, Settings, render::*};
use std::{io::Write, path::Path};
use wgpu::*;
fn main() {
    let p = Preview::open(Path::new(&std::env::args_os().nth(1).unwrap()), 1).unwrap();
    let frame = p.frame(&Settings::default());
    let adapter = pollster::block_on(
        Instance::default()
            .request_adapter(&RequestAdapterOptions { force_fallback_adapter: true, ..Default::default() }),
    )
    .unwrap();
    eprintln!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let size = Extent3d { width: 512, height: 512, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: 512 * 512 * 4,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let camera = Camera {
        view: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -16., -16., -50., 1.],
        projection: [0.0625, 0., 0., 0., 0., 0.0625, 0., 0., 0., 0., -0.02, 0., 0., 0., -1., 1.],
        eye: [16., 16., 50.],
    };
    Renderer::new(&device, format).draw(
        &device,
        &mut encoder,
        &texture.create_view(&Default::default()),
        [512, 512],
        &Scene {
            preview: &p,
            frame: &frame,
            camera: &camera,
            shells: &[],
            show_marker: false,
            marker_orientation: None,
        },
    );
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(2048), rows_per_image: None },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(MapMode::Read, .., |r| r.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    std::io::stdout().write_all(&buffer.slice(..).get_mapped_range()).unwrap();
}
