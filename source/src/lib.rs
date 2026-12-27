pub mod analysis;
pub mod assist;
#[cfg(test)]
mod checks;
pub mod math;
pub mod memory;
pub mod reader;
pub mod ride;
pub mod tune;

#[cfg(feature = "active")]
pub mod boost;

/// Percentage over stock for each Grip and power control.
pub const MAX_BOOST: u8 = 100;
