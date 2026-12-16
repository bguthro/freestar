//! The live view (stage 4c): the stock app's 4800 frame socket and the view's state, fed from the camera service.
//!
//! `wire` is the byte framing, `state` the view's state and its JSON, `hub` the fan-out of frames to the streaming clients,
//! `server` the 4800 socket, and `control` the three view methods behind a Unix socket the front will call at the switch-over.

pub mod colour;
pub mod control;
pub mod encode;
pub mod expose;
pub mod photo;
pub mod record;
pub mod focus;
pub mod hub;
pub mod manual;
pub mod rtp;
pub mod rtsp;
pub mod server;
pub mod state;
pub mod video;
pub mod wire;
