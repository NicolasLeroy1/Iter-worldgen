use iter_worldgen::{project, protocol};
use std::{
    env, fs,
    io::{self, Read, Write},
};
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let usage="iter-worldgen {sample|bank|surge|ash|rain|coast|rock|support|acoustic|volume|project-sample|project-tile|project-validate} [input.json|-] [output|-]\nRead a JSON request on stdin. volume writes raw NRRD. Use info for capabilities.";
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("{usage}");
        return Ok(());
    }
    if args == ["--version"] {
        println!("iter-worldgen {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args == ["info"] {
        println!(
            "{}",
            serde_json::json!({"engine":"iter-worldgen","version":env!("CARGO_PKG_VERSION"),"protocol":1,"project_protocol":2,
            "gpu_flood_compiled":cfg!(feature="gpu"),"materials":iter_worldgen::recipe::MATERIALS,
            "cohesion":iter_worldgen::recipe::HARDNESS,"field_precision":"float32","volume_format":"NRRD0005","voxel_window":true,"voxel_bricks":true,
            "adaptive_octree":true,"pass_resolution_m":true,"water_compartments":true,
            "voxel_materials":iter_worldgen::voxel::material_names()})
        );
        return Ok(());
    }
    if args == ["project-stream"] {
        return project::stream(io::stdin().lock(), io::BufWriter::new(io::stdout().lock()));
    }
    if args.len() > 3 {
        return Err(usage.into());
    }
    let reader: Box<dyn Read> = match args.get(1).map(String::as_str) {
        None | Some("-") => Box::new(io::stdin()),
        Some(p) => Box::new(fs::File::open(p).map_err(|e| e.to_string())?),
    };
    let mut buf = Vec::new();
    reader
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() > 32 * 1024 * 1024 {
        return Err("Request exceeds 32 MiB".into());
    }
    let request = serde_json::from_slice(&buf).map_err(|e| e.to_string())?;
    let bytes = match args[0].as_str() {
        "volume" => protocol::volume(request)?,
        "sample" => serde_json::to_vec(&protocol::sample(request)?).unwrap(),
        "project-validate" => serde_json::to_vec(&project::validate(request)?).unwrap(),
        "project-tile" => serde_json::to_vec(&project::tile(request)?).unwrap(),
        "project-sample" => serde_json::to_vec(&project::sample(request)?).unwrap(),
        "rain" => serde_json::to_vec(&iter_worldgen::rain::simulate(request)?).unwrap(),
        "ash" => serde_json::to_vec(&iter_worldgen::environment::ash(request)?).unwrap(),
        "coast" => serde_json::to_vec(&iter_worldgen::environment::coast(request)?).unwrap(),
        "rock" => serde_json::to_vec(&iter_worldgen::rock::density(request)?).unwrap(),
        "support" => serde_json::to_vec(&iter_worldgen::rock::support(request)?).unwrap(),
        "acoustic" => serde_json::to_vec(&iter_worldgen::environment::acoustic(request)?).unwrap(),
        "surge" => serde_json::to_vec(&iter_worldgen::surge::simulate(request)?).unwrap(),
        "bank" => serde_json::to_vec(&protocol::bank(request)?).unwrap(),
        _ => return Err(usage.into()),
    };
    match args.get(2).map(String::as_str) {
        None | Some("-") => io::stdout().lock().write_all(&bytes),
        Some(p) => fs::write(p, bytes),
    }
    .map_err(|e| e.to_string())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1)
    }
}
