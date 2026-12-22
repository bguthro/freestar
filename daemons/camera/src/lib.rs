//! Freestar's raw camera capture (stage 3): the IMX462 through the open `imx462` and `rkcif` drivers, no vendor ISP.

pub mod capture;
pub mod client;
pub mod device;
pub mod error;
pub mod fits;
pub mod frame;
pub mod metrics;
pub mod sensor;
pub mod shm;
pub mod stock;
pub mod view;
pub mod service;
#[cfg(target_os = "linux")]
pub mod v4l2;
