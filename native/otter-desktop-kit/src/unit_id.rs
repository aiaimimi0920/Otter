//! Fixed-length UUID generation for workspace unit IDs via Windows `CoCreateGuid`.
use otter_core::workspace_id::UnitId;
use windows::core::Result;

pub fn new_unit_id() -> Result<UnitId> {
    let guid = unsafe { windows::Win32::System::Com::CoCreateGuid()? };
    let tail = guid.data4;
    let text = format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1,
        guid.data2,
        guid.data3,
        tail[0],
        tail[1],
        tail[2],
        tail[3],
        tail[4],
        tail[5],
        tail[6],
        tail[7]
    );
    // Fixed-length ASCII UUIDs necessarily satisfy UnitId's bounded-string contract.
    Ok(UnitId::parse(&text).expect("generated UUID must be a valid unit ID"))
}
