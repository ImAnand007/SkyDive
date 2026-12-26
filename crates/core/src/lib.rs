//! The decision-making half of Tiller. Nothing here touches the operating system, the network or
//! the UI: those arrive through the traits in [`ports`], so every safety rule can be tested alone.

pub mod action;
pub mod agent;
pub mod broker;
pub mod geometry;
pub mod mock;
pub mod observation;
pub mod ports;
pub mod prompt;
pub mod risk;
pub mod stop;
