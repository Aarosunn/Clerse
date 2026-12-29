//! Clerse: what the allocator holds of the driver, against what was asked of it.

use ash::vk;
use gpu_alloc::{AllocationFlags, DeviceMapError, MappedMemoryRange, MemoryDevice, OutOfMemory};
use gpu_alloc_ash::AshMemoryDevice;
use std::{cell::RefCell, collections::HashMap, ptr::NonNull};

#[derive(Debug, Default)]
pub(super) struct Usage {
    asked: u64,
    held: HashMap<vk::DeviceMemory, u64>,
}

impl Usage {
    pub fn ask(&mut self, handle: usize, size: u64, of: crate::Memory) {
        self.asked += size;
        self.tell(format_args!("handle {handle} takes {size} bytes of {of:?}"));
    }

    pub fn give_back(&mut self, handle: usize, size: u64) {
        self.asked -= size;
        self.tell(format_args!("handle {handle} gives them back"));
    }

    fn tell(&self, what: std::fmt::Arguments) {
        log::info!(
            "Memory: {what}; {} KiB asked, {} KiB held in {} objects",
            self.asked / 1024,
            self.held.values().sum::<u64>() / 1024,
            self.held.len()
        );
    }
}

/// The driver, for the allocator, with each object it makes or frees written down.
pub(super) struct Counted<'a> {
    device: &'a AshMemoryDevice,
    usage: RefCell<&'a mut Usage>,
}

impl<'a> Counted<'a> {
    pub fn new(device: &'a ash::Device, usage: &'a mut Usage) -> Self {
        Self {
            device: AshMemoryDevice::wrap(device),
            usage: RefCell::new(usage),
        }
    }
}

impl MemoryDevice<vk::DeviceMemory> for Counted<'_> {
    unsafe fn allocate_memory(
        &self,
        size: u64,
        memory_type: u32,
        flags: AllocationFlags,
    ) -> Result<vk::DeviceMemory, OutOfMemory> {
        let memory = self.device.allocate_memory(size, memory_type, flags)?;
        self.usage.borrow_mut().held.insert(memory, size);
        Ok(memory)
    }

    unsafe fn deallocate_memory(&self, memory: vk::DeviceMemory) {
        self.usage.borrow_mut().held.remove(&memory);
        self.device.deallocate_memory(memory);
    }

    unsafe fn map_memory(
        &self,
        memory: &mut vk::DeviceMemory,
        offset: u64,
        size: u64,
    ) -> Result<NonNull<u8>, DeviceMapError> {
        self.device.map_memory(memory, offset, size)
    }

    unsafe fn unmap_memory(&self, memory: &mut vk::DeviceMemory) {
        self.device.unmap_memory(memory)
    }

    unsafe fn invalidate_memory_ranges(
        &self,
        ranges: &[MappedMemoryRange<'_, vk::DeviceMemory>],
    ) -> Result<(), OutOfMemory> {
        self.device.invalidate_memory_ranges(ranges)
    }

    unsafe fn flush_memory_ranges(
        &self,
        ranges: &[MappedMemoryRange<'_, vk::DeviceMemory>],
    ) -> Result<(), OutOfMemory> {
        self.device.flush_memory_ranges(ranges)
    }
}
