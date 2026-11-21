//! Sections and elevations drawn from the tagged plans (design §4.3): a 2.5D model of the building,
//! projected onto a vertical plane with exact hidden-line removal.

#[allow(dead_code, reason = "B-U13 and B-U14 project the building through it")]
mod hidden;
#[allow(dead_code, reason = "B-U13 and B-U14 read the building through it")]
mod model;
