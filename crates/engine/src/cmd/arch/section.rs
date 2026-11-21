//! Sections and elevations drawn from the tagged plans (design §4.3): a 2.5D model of the building,
//! projected onto a vertical plane with exact hidden-line removal.

#[allow(dead_code, reason = "B-U14 projects the building through it")]
mod hidden;
#[allow(dead_code, reason = "B-U14 reads the building through it")]
mod model;
#[allow(dead_code, reason = "B-U14 projects the building through it")]
mod project;
