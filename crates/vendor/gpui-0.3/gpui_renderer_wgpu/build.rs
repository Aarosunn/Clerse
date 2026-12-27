//! Compiles the shaders for Vulkan here, not in each start of the app: wgpu parses and checks WGSL for
//! 20 ms, and keeps the parsed module (1.2 MB) as long as a pipeline made from it.

use naga::back::spv;
use naga::proc::{BoundsCheckPolicies, BoundsCheckPolicy};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use std::{env, error::Error, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let mut source = String::new();
    for part in ["src/shaders.wgsl", "src/shaders_storage.wgsl"] {
        println!("cargo::rerun-if-changed={part}");
        source += &fs::read_to_string(part)?;
    }
    println!("cargo::rerun-if-changed=build.rs");
    let module = (naga::front::wgsl::parse_str(&source)).map_err(|e| e.emit_to_string(&source))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(&source))?;
    let options = spv::Options {
        flags: spv::WriterFlags::empty(),
        bounds_check_policies: BoundsCheckPolicies {
            index: BoundsCheckPolicy::Restrict,
            buffer: BoundsCheckPolicy::Restrict,
            image_load: BoundsCheckPolicy::Restrict,
            binding_array: BoundsCheckPolicy::Unchecked,
        },
        ..Default::default()
    };
    let words = spv::write_vec(&module, &info, &options, None)?;
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let names: Vec<&str> = module.entry_points.iter().map(|e| &*e.name).collect();
    let out = env::var("OUT_DIR")?;
    fs::write(Path::new(&out).join("shaders.spv"), bytes)?;
    fs::write(
        Path::new(&out).join("entry_points.rs"),
        format!("&{names:?}"),
    )?;
    Ok(())
}
