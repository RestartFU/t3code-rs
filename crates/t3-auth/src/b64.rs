use base64::alphabet::URL_SAFE;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use base64::engine::DecodePaddingMode;
use base64::Engine;

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

pub fn encode(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(value: &str) -> Option<Vec<u8>> {
    LENIENT.decode(value).ok()
}

pub fn decode_utf8(value: &str) -> Option<String> {
    String::from_utf8(decode(value)?).ok()
}

pub fn decode_canonical(value: &str) -> Option<Vec<u8>> {
    let bytes = decode(value)?;
    (encode(&bytes) == value).then_some(bytes)
}
