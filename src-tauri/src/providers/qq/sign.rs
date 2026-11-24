use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use sha1::{Digest, Sha1};

const P1_INDICES: [usize; 8] = [23, 14, 6, 36, 16, 40, 7, 19];
const P2_INDICES: [usize; 8] = [16, 1, 32, 12, 19, 27, 8, 5];
const SCRAMBLE: [u8; 20] = [
    89, 39, 179, 150, 218, 82, 58, 252, 177, 52, 186, 123, 120, 64, 242, 133, 143, 161, 121, 179,
];

pub(super) fn zzc_sign(payload: &str) -> String {
    let digest = Sha1::digest(payload.as_bytes());
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<String>();
    let p1 = P1_INDICES
        .iter()
        .filter_map(|index| hex.as_bytes().get(*index))
        .map(|byte| char::from(*byte))
        .collect::<String>();
    let p2 = P2_INDICES
        .iter()
        .filter_map(|index| hex.as_bytes().get(*index))
        .map(|byte| char::from(*byte))
        .collect::<String>();
    let mut scrambled = [0_u8; 20];
    for (index, output) in scrambled.iter_mut().enumerate() {
        let byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .expect("SHA-1 output is hexadecimal");
        *output = SCRAMBLE[index] ^ byte;
    }
    let encoded = BASE64_STANDARD
        .encode(scrambled)
        .replace(['/', '+', '='], "");
    format!("zzc{p1}{encoded}{p2}").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pinned_reference_vector() {
        assert_eq!(
            zzc_sign("test"),
            "zzc3aeb15c8g08cxbjovqteliiq9ebaheowma1999c1cf"
        );
    }
}
