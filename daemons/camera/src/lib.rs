//! Freestar's raw camera capture (stage 3): the IMX462 through the open `imx462` and `rkcif` drivers, no vendor ISP.

pub mod error;
pub mod fits;
pub mod frame;
pub mod sensor;
