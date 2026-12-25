# blade-graphics 0.7.1, patched for Clerse

Copy of the crates.io release `blade-graphics 0.7.1` (MIT, as its `Cargo.toml` says), what gpui 0.2.2 draws through, used through
`[patch.crates-io]` in the workspace `Cargo.toml`. The pictures in `etc/` were left out; nothing else differs except what is listed
here. Only the Vulkan side is changed. A gpui that draws with something else needs no such copy.

- `Cargo.toml`: two warnings are off that rustc does not show for a crate of the registry.
- `src/vulkan/init.rs` (`BLOCK`): a picture or buffer of 1 MiB or more gets memory of its own, of its size; smaller ones share
  blocks of 1 or 2 MiB. 0.7.1 takes gpu-alloc's settings for prototypes: up to 32 MiB all goes into blocks, by halves. A size is
  rounded up to a power of two, a new block is twice that, at least 8 MiB, and no later block is smaller than the largest before.
  So Clerse's empty window of 1600 x 1000, which needs 32 MiB, held 80 (88 where shared memory is of another type, as on Intel).
  The price: more calls to the driver when pictures come and go, and more objects (NVIDIA allows 4096 at once).
- `src/vulkan/counted.rs` (new), `src/vulkan/resource.rs`: each buffer and texture says in the log (level info) how many bytes
  it asked for, and how much the allocator holds of the driver by then; `src/vulkan/surface.rs` how many pictures the window
  has. `CLERSE_GPU_MEMORY=<file>` (gpui's `platform/blade/checks.rs`) writes it down, `dev/scripts/tools/gpu-mem.sh` adds it up.
- `src/vulkan/init.rs` (`hear_validation`): with `validation`, what the validation layer finds goes to the log. 0.7.1 loads the
  layer and leaves its messages to the layer's own settings.
- `src/vulkan/init.rs` (`inspect_adapter`): the properties of `VK_KHR_portability_subset` are asked for only where there is such
  an extension. The validation layer calls the rest a fault, and it was the only one it found.
