use crate::grid::Grid;
use wgpu::util::DeviceExt;
pub fn flood(g: &mut Grid, bed: &[f32], source: &[f32], ticks: usize) -> Result<(), String> {
    pollster::block_on(run(g, bed, source, ticks))
}
async fn run(g: &mut Grid, bed: &[f32], source: &[f32], ticks: usize) -> Result<(), String> {
    use wgpu::*;
    let instance = Instance::default();
    let adapter = instance
        .request_adapter(&RequestAdapterOptions::default())
        .await
        .ok_or("No compute adapter available")?;
    let (device, queue) = adapter
        .request_device(&DeviceDescriptor::default(), None)
        .await
        .map_err(|e| e.to_string())?;
    let buffer = |label, data: &[u8], usage| {
        device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some(label),
            contents: data,
            usage,
        })
    };
    let storage = BufferUsages::STORAGE;
    let (steps, factor) = crate::water::timestep(g.pitch);
    let domain: Vec<[f32; 4]> = (0..bed.len())
        .map(|i| {
            [
                bed[i],
                source[i] / steps as f32,
                g.active[i] as u8 as f32,
                factor,
            ]
        })
        .collect();
    let geom = buffer("terrain", bytemuck::cast_slice(&domain), storage);
    let depth = buffer(
        "depth",
        bytemuck::cast_slice(&g.water),
        storage | BufferUsages::COPY_SRC,
    );
    let flux = device.create_buffer(&BufferDescriptor {
        label: Some("face flux"),
        size: (domain.len() * 16) as u64,
        usage: storage,
        mapped_at_creation: false,
    });
    let dims = buffer(
        "size",
        bytemuck::cast_slice(&[g.width as u32, g.height as u32, 0, 0]),
        BufferUsages::UNIFORM,
    );
    let size = (domain.len() * 4) as u64;
    let read = device.create_buffer(&BufferDescriptor {
        label: Some("read depth"),
        size,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("closed water"),
        source: ShaderSource::Wgsl(include_str!("water.wgsl").into()),
    });
    let pipeline = |entry| {
        device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: entry,
        })
    };
    let flow = pipeline("flow");
    let gather = pipeline("gather");
    let group = |pipe: &ComputePipeline| {
        device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: geom.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: depth.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: flux.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: dims.as_entire_binding(),
                },
            ],
        })
    };
    let groups = [group(&flow), group(&gather)];
    for first in (0..ticks * steps).step_by(128) {
        let mut commands = device.create_command_encoder(&CommandEncoderDescriptor::default());
        for _ in 0..(ticks * steps - first).min(128) {
            for (pipe, bindings) in [(&flow, &groups[0]), (&gather, &groups[1])] {
                let mut pass = commands.begin_compute_pass(&ComputePassDescriptor::default());
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bindings, &[]);
                pass.dispatch_workgroups(
                    (g.width as u32).div_ceil(8),
                    (g.height as u32).div_ceil(8),
                    1,
                );
            }
        }
        queue.submit(Some(commands.finish()));
        device.poll(Maintain::Wait);
    }
    let mut commands = device.create_command_encoder(&CommandEncoderDescriptor::default());
    commands.copy_buffer_to_buffer(&depth, 0, &read, 0, size);
    queue.submit(Some(commands.finish()));
    let slice = read.slice(..);
    let (send, recv) = std::sync::mpsc::channel();
    slice.map_async(MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(Maintain::Wait);
    recv.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    g.water
        .copy_from_slice(bytemuck::cast_slice(&slice.get_mapped_range()));
    read.unmap();
    Ok(())
}
