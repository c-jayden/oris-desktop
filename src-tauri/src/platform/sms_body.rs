// Decode only the known root-string grammar produced by NSArchiver for attributed
// strings. Never instantiate archive objects, scan for printable runs, or infer text.
pub fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.len() > 65_536 {
        return None;
    }
    const HEADER: &[u8] = b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@\x84\x84\x84";
    let rest = bytes.strip_prefix(HEADER)?;
    let (rest,reference)=if let Some(rest)=rest.strip_prefix(b"\x12NSAttributedString\x00\x84\x84\x08NSObject\x00\x85\x92\x84\x84\x84"){(rest,0x94)}else if let Some(rest)=rest.strip_prefix(b"\x19NSMutableAttributedString\x00\x84\x84\x12NSAttributedString\x00\x84\x84\x08NSObject\x00\x85\x92\x84\x84\x84"){(rest,0x95)}else{return None;};
    let rest = rest
        .strip_prefix(b"\x08NSString\x01")
        .or_else(|| rest.strip_prefix(b"\x0fNSMutableString\x01\x84\x84\x08NSString\x01"))?;
    let rest = rest.strip_prefix(&[reference, 0x84, 0x01, b'+'])?;
    let (length, offset) = match *rest.first()? {
        n @ 0..=127 => (usize::from(n), 1),
        0x81 => (
            usize::from(u16::from_le_bytes(rest.get(1..3)?.try_into().ok()?)),
            3,
        ),
        0x82 => (
            u32::from_le_bytes(rest.get(1..5)?.try_into().ok()?) as usize,
            5,
        ),
        _ => return None,
    };
    if length == 0 || length > 30_000 || rest.get(offset + length) != Some(&0x86) {
        return None;
    }
    let text = std::str::from_utf8(rest.get(offset..offset + length)?).ok()?;
    if text.contains(['\0', '\u{fffc}']) || text.chars().count() > 10_000 {
        return None;
    }
    Some(text.to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_synthetic_foundation_archives_preserve_unicode_and_length() {
        let short = include_bytes!("../../tests/fixtures/sms/attributed-code.bin");
        let mutable = include_bytes!("../../tests/fixtures/sms/mutable-code.bin");
        assert_eq!(
            decode(short).unwrap(),
            "【测试服务】验证码 482916，5分钟内有效。"
        );
        assert_eq!(decode(mutable), decode(short));
        assert_eq!(
            decode(include_bytes!(
                "../../tests/fixtures/sms/attributed-long.bin"
            ))
            .unwrap()
            .chars()
            .count(),
            300
        );
        assert!(decode(&short[..80]).is_none());
        let mut corrupt = short.to_vec();
        corrupt[0] = 0;
        assert!(decode(&corrupt).is_none());
        assert!(decode(b"metadata 482916 NSString printable text").is_none());
    }
}
