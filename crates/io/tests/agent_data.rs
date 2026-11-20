//! The drawing key and AI region registry (`Drawing::agent`) survive DXF and DWG saves, are
//! left out of drawings without them, and a damaged record never fails the file.

use cadcraft_doc::{AgentData, AgentRegion, Drawing};
use cadcraft_io::{read_dxf, write_dxf};

const KEY: &str = "0123456789abcdef0123456789abcdef";

fn with_agent() -> Drawing {
    let mut d = Drawing::new_metric();
    let mut regions = vec![AgentRegion { name: "T1".into(), label: "Tầng 1".into(), origin: [0.0, 0.0], size: [8000.0, 12000.0] }];
    // Enough regions that the JSON spans several XRECORD strings.
    regions.extend((0..30).map(|i| AgentRegion {
        name: format!("R{i}"),
        label: String::new(),
        origin: [f64::from(i) * 10_000.0, -2500.5],
        size: [7500.25, 9000.0],
    }));
    d.agent = AgentData { key: Some(KEY.into()), regions };
    d
}

#[test]
fn agent_data_round_trips_through_dxf() {
    let d = with_agent();
    let back = read_dxf(write_dxf(&d).as_bytes()).unwrap();
    assert_eq!(back.agent, d.agent);
}

#[test]
fn agent_data_round_trips_through_dwg() {
    let d = with_agent();
    let bytes = cadcraft_io::write(&d, "a.dwg").unwrap();
    let back = cadcraft_io::read(&bytes, "a.dwg").unwrap();
    assert_eq!(back.agent, d.agent);
}

#[test]
fn a_drawing_without_agent_data_writes_no_agent_record() {
    assert!(!write_dxf(&Drawing::new_metric()).contains("CADCRAFT_AGENT"));
}

#[test]
fn a_damaged_agent_record_reads_as_empty() {
    let mut d = Drawing::new_metric();
    d.agent.key = Some(KEY.into());
    let good = format!("{{\"key\":\"{KEY}\"}}");
    let dxf = write_dxf(&d);
    assert!(dxf.contains(&good), "the record is written as one string");
    let damaged = dxf.replace(&good, "{\"key\":\"nope\"");
    let back = read_dxf(damaged.as_bytes()).unwrap();
    assert_eq!(back.agent.key, None);
}
