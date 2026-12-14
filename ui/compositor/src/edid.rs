//! Who made a screen and what it is, from its EDID: the maker's three-letter
//! code, the model name and the serial number. Brasa's settings remember each
//! screen's arrangement by these, so a screen keeps its settings on any port.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub make: String,
    pub model: String,
    pub serial: String,
}

impl Identity {
    /// "Make Model Serial", leaving out what the screen didn't say.
    pub fn id(&self) -> String {
        [&self.make, &self.model, &self.serial].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Read the parts of an EDID block Brasa uses. `None` if it isn't one.
pub fn parse(edid: &[u8]) -> Option<Identity> {
    if edid.len() < 128 || edid[0..8] != [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00] {
        return None;
    }
    // Maker: three letters, five bits each ('A' is 1).
    let m = u16::from_be_bytes([edid[8], edid[9]]);
    let letter = |shift: u16| char::from(b'A' - 1 + ((m >> shift) & 0x1F) as u8);
    let make = [letter(10), letter(5), letter(0)].iter().collect::<String>();
    let product = u16::from_le_bytes([edid[10], edid[11]]);
    let serial_number = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);

    let mut model = String::new();
    let mut serial = String::new();
    // Four 18-byte descriptors; text ones start with 0 0 0 <tag> 0.
    for start in [54, 72, 90, 108] {
        let d = &edid[start..start + 18];
        if d[0] != 0 || d[1] != 0 || d[2] != 0 {
            continue;
        }
        let text: String = d[5..18].iter().take_while(|&&b| b != b'\n' && b != 0).map(|&b| b as char).collect::<String>().trim().to_string();
        match d[3] {
            0xFC => model = text,
            0xFF => serial = text,
            _ => {}
        }
    }
    if model.is_empty() {
        model = format!("{product:04X}");
    }
    if serial.is_empty() && serial_number != 0 {
        serial = serial_number.to_string();
    }
    Some(Identity { make, model, serial })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up but well-formed EDID: maker "BRS", model "Test Screen", serial "SN42".
    fn sample() -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        let code = |c: u8| (c - b'A' + 1) as u16;
        let m = (code(b'B') << 10) | (code(b'R') << 5) | code(b'S');
        e[8..10].copy_from_slice(&m.to_be_bytes());
        e[10..12].copy_from_slice(&0x1234u16.to_le_bytes());
        let text = |e: &mut Vec<u8>, at: usize, tag: u8, s: &str| {
            e[at + 3] = tag;
            let mut bytes = s.as_bytes().to_vec();
            bytes.push(b'\n');
            bytes.resize(13, b' ');
            e[at + 5..at + 18].copy_from_slice(&bytes);
        };
        text(&mut e, 72, 0xFC, "Test Screen");
        text(&mut e, 90, 0xFF, "SN42");
        e[54] = 1; // a timing descriptor, not text
        e
    }

    #[test]
    fn reads_make_model_and_serial() {
        let id = parse(&sample()).unwrap();
        assert_eq!(id, Identity { make: "BRS".into(), model: "Test Screen".into(), serial: "SN42".into() });
        assert_eq!(id.id(), "BRS Test Screen SN42");
    }

    #[test]
    fn falls_back_to_codes() {
        let mut e = sample();
        e[72..108].fill(1);
        e[12..16].copy_from_slice(&7u32.to_le_bytes());
        let id = parse(&e).unwrap();
        assert_eq!((id.model.as_str(), id.serial.as_str()), ("1234", "7"));
    }

    #[test]
    fn rejects_other_data() {
        assert!(parse(&[0u8; 128]).is_none());
        assert!(parse(&[0u8; 10]).is_none());
    }
}
