//! Photo annotation: XMP import, the annotation index and the incremental job (task 0425).

pub(crate) mod capability;
pub(crate) mod caption;
pub(crate) mod clusters;
pub(crate) mod culling;
pub(crate) mod culling_executor;
pub(crate) mod delta;
pub(crate) mod estimate;
pub(crate) mod faces;
pub(crate) mod follow;
pub(crate) mod host;
pub(crate) mod job;
pub(crate) mod labels;
pub(crate) mod model;
pub(crate) mod reduced;
pub(crate) mod reuse;
pub(crate) mod scan;
pub(crate) mod source;
pub(crate) mod source_store;
pub(crate) mod stage;
pub(crate) mod store;
pub(crate) mod tags;
pub(crate) mod vectors;
pub(crate) mod write_back;
pub(crate) mod write_back_executor;

#[cfg(test)]
mod caption_tests;
#[cfg(test)]
mod culling_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tag_tests;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod write_back_tests;
