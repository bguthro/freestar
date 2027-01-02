//! Freestar's stacking (stage 4a): calibrate, debayer, register and stack saved sub-frames into stock's file shape.

pub mod annotate;
pub mod background;
pub mod calib;
pub mod calibrate;
pub mod comet;
pub mod darks;
pub mod debayer;
pub mod disc;
pub mod epoch;
pub mod error;
pub mod focus;
pub use freestar_optics::focuser;
pub mod fits;
pub mod gate;
pub mod hpc;
pub mod imu;
pub mod stocktemp;
pub mod live;
pub mod metrics;
pub mod mosaic;
pub mod pipeline;
pub mod register;
pub mod sharpen;
pub mod stack;
pub mod subframe;
pub mod stackd;
