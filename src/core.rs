use crate::neighbors::Direction;
use crate::{Coord, GeohashError, Neighbors, Rect};
use alloc::string::{String, ToString};
use core::ops::Range;

const LEN_RANGE: Range<usize> = 1..13;
const MAX_LEN: usize = 12;

// the alphabet for the base32 encoding used in geohashing
#[rustfmt::skip]
const BASE32_BYTES: [u8; 32] = *b"0123456789bcdefghjkmnpqrstuvwxyz";

// array that is indexed into to get the value of a character in our base32 alphabet
#[rustfmt::skip]
const DECODER: [u8; 256] = [
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
    0x08, 0x09, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x10, 0xff, 0x11, 0x12, 0xff, 0x13, 0x14, 0xff,
    0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c,
    0x1d, 0x1e, 0x1f, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,

    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
];

// bit shifting functions used in encoding and decoding

// spread takes a u32 and deposits its bits into the even bit positions of a u64
#[inline]
fn spread(x: u32) -> u64 {
    #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
    {
        // SAFETY: `bmi2` is enabled at compile time by the cfg predicate above.
        unsafe { core::arch::x86_64::_pdep_u64(x as u64, 0x5555_5555_5555_5555) }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
    {
        let mut new_x = x as u64;
        new_x = (new_x | (new_x << 16)) & 0x0000ffff0000ffff;
        new_x = (new_x | (new_x << 8)) & 0x00ff00ff00ff00ff;
        new_x = (new_x | (new_x << 4)) & 0x0f0f0f0f0f0f0f0f;
        new_x = (new_x | (new_x << 2)) & 0x3333333333333333;
        new_x = (new_x | (new_x << 1)) & 0x5555555555555555;

        new_x
    }
}

// spreads the inputs, then shifts the y input and does a bitwise or to fill the remaining bits in x
#[inline]
fn interleave(x: u32, y: u32) -> u64 {
    #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
    {
        // SAFETY: `bmi2` is enabled at compile time by the cfg predicate above.
        unsafe {
            core::arch::x86_64::_pdep_u64(x as u64, 0x5555_5555_5555_5555)
                | core::arch::x86_64::_pdep_u64(y as u64, 0xaaaa_aaaa_aaaa_aaaa)
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
    {
        spread(x) | (spread(y) << 1)
    }
}

// squashes the even bit positions of a u64 into a u32
#[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
#[inline]
fn squash(x: u64) -> u32 {
    let mut new_x = x & 0x5555555555555555;
    new_x = (new_x | (new_x >> 1)) & 0x3333333333333333;
    new_x = (new_x | (new_x >> 2)) & 0x0f0f0f0f0f0f0f0f;
    new_x = (new_x | (new_x >> 4)) & 0x00ff00ff00ff00ff;
    new_x = (new_x | (new_x >> 8)) & 0x0000ffff0000ffff;
    new_x |= new_x >> 16;
    new_x as u32
}

// uses the squash function to create a 32 from the even bits
// then shifts the input right and squashes to create a u32 from the odd bits
#[inline]
fn deinterleave(x: u64) -> (u32, u32) {
    #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
    {
        // SAFETY: `bmi2` is enabled at compile time by the cfg predicate above.
        unsafe {
            (
                core::arch::x86_64::_pext_u64(x, 0x5555_5555_5555_5555) as u32,
                core::arch::x86_64::_pext_u64(x, 0xaaaa_aaaa_aaaa_aaaa) as u32,
            )
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
    {
        (squash(x), squash(x >> 1))
    }
}

#[inline]
fn spread_odd(x: u32) -> u64 {
    #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
    {
        // SAFETY: `bmi2` is enabled at compile time by the cfg predicate above.
        unsafe { core::arch::x86_64::_pdep_u64(x as u64, 0xaaaa_aaaa_aaaa_aaaa) }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
    {
        spread(x) << 1
    }
}

#[inline]
fn quantize_lat(lat: f64) -> u32 {
    // divides the latitude by 180, then adds 1.5 to give a value between 1 and 2
    // then we take the first 32 bits of the significand as a u32
    ((lat * 0.005555555555555556 + 1.5).to_bits() >> 20) as u32
}

#[inline]
fn quantize_lon(lon: f64) -> u32 {
    // same as latitude, but a division by 360 instead of 180
    ((lon * 0.002777777777777778 + 1.5).to_bits() >> 20) as u32
}

#[inline]
fn encode_interleaved(mut interleaved_int: u64, len: usize) -> String {
    let mut buf = [0u8; MAX_LEN];
    for slot in &mut buf[..len] {
        // shifts so that the high 5 bits are now the low five bits (always in 0..32)
        let code = (interleaved_int >> 59) as usize;
        *slot = BASE32_BYTES[code];
        interleaved_int <<= 5;
    }
    // SAFETY: `BASE32_BYTES` contains exclusively 7-bit ASCII bytes.
    unsafe { core::str::from_utf8_unchecked(&buf[..len]) }.to_string()
}

#[inline]
fn coord_to_interleaved(c: Coord<f64>) -> Result<u64, GeohashError> {
    let max_lat = 90f64;
    let min_lat = -90f64;
    let max_lon = 180f64;
    let min_lon = -180f64;

    if !(min_lon..=max_lon).contains(&c.x) || !(min_lat..=max_lat).contains(&c.y) {
        return Err(GeohashError::InvalidCoordinateRange(c));
    }

    Ok(interleave(quantize_lat(c.y), quantize_lon(c.x)))
}

/// Encode a coordinate to a geohash with length `len`.
///
/// ### Examples
///
/// Encoding a coordinate to a length five geohash:
///
/// ```rust
/// let coord = geohash::Coord { x: -120.6623, y: 35.3003 };
///
/// let geohash_string = geohash::encode(coord, 5).expect("Invalid coordinate");
///
/// assert_eq!(geohash_string, "9q60y");
/// ```
///
/// Encoding a coordinate to a length ten geohash:
///
/// ```rust
/// let coord = geohash::Coord { x: -120.6623, y: 35.3003 };
///
/// let geohash_string = geohash::encode(coord, 10).expect("Invalid coordinate");
///
/// assert_eq!(geohash_string, "9q60y60rhs");
/// ```
pub fn encode(c: Coord<f64>, len: usize) -> Result<String, GeohashError> {
    if !LEN_RANGE.contains(&len) {
        return Err(GeohashError::InvalidLength(len));
    }

    let interleaved_int = coord_to_interleaved(c)?;
    Ok(encode_interleaved(interleaved_int, len))
}

/// Encode a coordinate to a geohash.
///
/// This can be used to avoid the allocation required for [`encode`].
///
/// ### Examples
///
/// Encoding a coordinate to a length five geohash:
///
/// ```rust
/// let coord = geohash::Coord { x: -120.6623, y: 35.3003 };
///
/// let geohash_iter = geohash::encode_iter(coord).expect("Invalid coordinate");
///
/// assert_eq!(geohash_iter.take(5).collect::<Vec<_>>(), ['9', 'q', '6', '0', 'y']);
/// ```
///
/// Encoding a coordinate to a geohash with the maximum supported length:
///
/// ```rust
/// let coord = geohash::Coord { x: -120.6623, y: 35.3003 };
///
/// let geohash_iter = geohash::encode_iter(coord).expect("Invalid coordinate");
///
/// assert_eq!(geohash_iter.collect::<Vec<_>>(), ['9', 'q', '6', '0', 'y', '6', '0', 'r', 'h', 's', 'g', 'g']);
/// ```
pub fn encode_iter(c: Coord<f64>) -> Result<impl Iterator<Item = char>, GeohashError> {
    let mut interleaved_int = coord_to_interleaved(c)?;

    // loop through and take the first 5 bits of the interleaved value each iteration
    Ok(LEN_RANGE.map(move |_| {
        // shifts so that the high 5 bits are now the low five bits (always in 0..32)
        let code = (interleaved_int >> 59) as usize;
        // uses that value to index into the array of base32 codes
        let out = BASE32_BYTES[code] as char;
        // shifts the interleaved bits left by 5, so we get the next 5 bits on the next iteration
        interleaved_int <<= 5;
        out
    }))
}

#[inline]
fn decode_hash_int(hash_str: &str) -> Result<(u64, u32), GeohashError> {
    let len = hash_str.len();

    if len == 0 {
        return Err(GeohashError::InvalidHash(
            "Hash string must not be empty".to_string(),
        ));
    }

    if len > MAX_LEN {
        return Err(GeohashError::InvalidHash(
            "Length of hash string greater than maximum allowed length".to_string(),
        ));
    }

    let mut int_hash: u64 = 0;
    let mut invalid: u8 = 0;
    for &c in hash_str.as_bytes() {
        // getting the value from the array converts from the base32 alphabet to an integer value
        let hash_value = DECODER[c as usize];
        invalid |= hash_value;
        // shift int_hash and deposit the newly decoded bits into its lowest bits
        int_hash = (int_hash << 5) | (hash_value as u64);
    }

    if invalid & 0x80 != 0 {
        for &c in hash_str.as_bytes() {
            if DECODER[c as usize] == 0xff {
                return Err(GeohashError::InvalidHashCharacter(c as char));
            }
        }
    }

    Ok((int_hash, (len * 5) as u32))
}

/// Decode geohash string into latitude, longitude
///
/// Parameters:
/// Geohash encoded `&str`
///
/// Returns:
/// A four-element tuple describes a bound box:
/// * min_lat
/// * max_lat
/// * min_lon
/// * max_lon
pub fn decode_bbox(hash_str: &str) -> Result<Rect<f64>, GeohashError> {
    let (int_hash, bits) = decode_hash_int(hash_str)?;
    Ok(bbox_int_with_precision(int_hash, bits))
}

#[inline]
fn decode_range(x: u32, r: f64) -> f64 {
    // f64 in the range 1 to 2 where 1 would represent -r and 2 would represent r
    let p = f64::from_bits(((x as u64) << 20) | (1023 << 52));
    // converts the value between 1 and 2 to a value between -r and r
    2.0 * r * (p - 1.0) - r
}

#[inline]
fn error_with_precision(bits: u32) -> (f64, f64) {
    let lat_bits = bits / 2;
    let long_bits = bits - lat_bits;

    // `bits` is at most 60, so `lat_bits` and `long_bits` are at most 30.
    // Subtracting the bit count from the IEEE-754 binary64 exponent field is
    // exact for normal powers of two and equivalent to `ldexp(scale, -n)`.
    let lat_err = f64::from_bits(180.0_f64.to_bits() - ((lat_bits as u64) << 52));
    let long_err = f64::from_bits(360.0_f64.to_bits() - ((long_bits as u64) << 52));
    (lat_err, long_err)
}

#[inline]
fn decode_bounds_with_precision(hash: u64, bits: u32) -> (f64, f64, f64, f64) {
    let full_hash = hash << (64 - bits);
    let (lat_int, long_int) = deinterleave(full_hash);
    let lat = decode_range(lat_int, 90.0);
    let long = decode_range(long_int, 180.0);
    let (lat_err, long_err) = error_with_precision(bits);
    (long, lat, long + long_err, lat + lat_err)
}

fn bbox_int_with_precision(hash: u64, bits: u32) -> Rect<f64> {
    let (min_lon, min_lat, max_lon, max_lat) = decode_bounds_with_precision(hash, bits);

    Rect::new(
        Coord {
            x: min_lon,
            y: min_lat,
        },
        Coord {
            x: max_lon,
            y: max_lat,
        },
    )
}

#[inline]
fn wrap_period(x: f64, period: f64) -> f64 {
    // Neighbor coordinates are shifted by at most one cell width (<= 45 deg),
    // so `x` always lies in `(-period, 2 * period)`.
    if x >= period {
        x - period
    } else if x < 0.0 {
        x + period
    } else {
        x
    }
}

/// Decode a geohash into a coordinate with some longitude/latitude error. The
/// return value is `(<coordinate>, <longitude error>, <latitude error>)`.
///
/// ### Examples
///
/// Decoding a length five geohash:
///
/// ```rust
/// let geohash_str = "9q60y";
///
/// let decoded = geohash::decode(geohash_str).expect("Invalid hash string");
///
/// assert_eq!(
///     decoded,
///     (
///         geohash::Coord {
///             x: -120.65185546875,
///             y: 35.31005859375,
///         },
///         0.02197265625,
///         0.02197265625,
///     ),
/// );
/// ```
///
/// Decoding a length ten geohash:
///
/// ```rust
/// let geohash_str = "9q60y60rhs";
///
/// let decoded = geohash::decode(geohash_str).expect("Invalid hash string");
///
/// assert_eq!(
///     decoded,
///     (
///         geohash::Coord {
///             x: -120.66229999065399,
///             y: 35.300298035144806,
///         },
///         0.000005364418029785156,
///         0.000002682209014892578,
///     ),
/// );
/// ```
pub fn decode(hash_str: &str) -> Result<(Coord<f64>, f64, f64), GeohashError> {
    let (int_hash, bits) = decode_hash_int(hash_str)?;
    let (min_lon, min_lat, max_lon, max_lat) = decode_bounds_with_precision(int_hash, bits);
    Ok((
        Coord {
            x: (min_lon + max_lon) * 0.5,
            y: (min_lat + max_lat) * 0.5,
        },
        (max_lon - min_lon) * 0.5,
        (max_lat - min_lat) * 0.5,
    ))
}

/// Find neighboring geohashes for the given geohash and direction.
///
/// ### Examples
///
/// ```
/// # use geohash::Direction;
/// # fn main() {
/// let geohash_str = "9q60y60rhs";
///
/// let neighbor = geohash::neighbor(geohash_str, Direction::N).expect("Invalid hash string");
///
/// assert_eq!(neighbor, "9q60y60rht".to_owned());
/// # }
/// ```
pub fn neighbor(hash_str: &str, direction: Direction) -> Result<String, GeohashError> {
    let (coord, lon_err, lat_err) = decode(hash_str)?;
    let (dlat, dlng) = direction.to_tuple();
    let neighbor_coord = Coord {
        x: wrap_period((coord.x + 2f64 * lon_err.abs() * dlng) + 180.0, 360.0) - 180.0,
        y: wrap_period((coord.y + 2f64 * lat_err.abs() * dlat) + 90.0, 180.0) - 90.0,
    };
    encode(neighbor_coord, hash_str.len())
}

/// Find all neighboring geohashes for the given geohash.
///
/// ### Examples
///
/// ```
/// let geohash_str = "9q60y60rhs";
///
/// let neighbors = geohash::neighbors(geohash_str).expect("Invalid hash string");
///
/// assert_eq!(
///     neighbors,
///     geohash::Neighbors {
///         n: "9q60y60rht".to_owned(),
///         ne: "9q60y60rhv".to_owned(),
///         e: "9q60y60rhu".to_owned(),
///         se: "9q60y60rhg".to_owned(),
///         s: "9q60y60rhe".to_owned(),
///         sw: "9q60y60rh7".to_owned(),
///         w: "9q60y60rhk".to_owned(),
///         nw: "9q60y60rhm".to_owned(),
///     }
/// );
/// ```
pub fn neighbors(hash_str: &str) -> Result<Neighbors, GeohashError> {
    let (coord, lon_err, lat_err) = decode(hash_str)?;
    let len = hash_str.len();
    let lon_step = 2f64 * lon_err.abs();
    let lat_step = 2f64 * lat_err.abs();

    let lat_s = wrap_period((coord.y - lat_step) + 90.0, 180.0) - 90.0;
    let lat_c = wrap_period(coord.y + 90.0, 180.0) - 90.0;
    let lat_n = wrap_period((coord.y + lat_step) + 90.0, 180.0) - 90.0;

    let lon_w = wrap_period((coord.x - lon_step) + 180.0, 360.0) - 180.0;
    let lon_c = wrap_period(coord.x + 180.0, 360.0) - 180.0;
    let lon_e = wrap_period((coord.x + lon_step) + 180.0, 360.0) - 180.0;

    let lat_s_sp = spread(quantize_lat(lat_s));
    let lat_c_sp = spread(quantize_lat(lat_c));
    let lat_n_sp = spread(quantize_lat(lat_n));

    let lon_w_sp = spread_odd(quantize_lon(lon_w));
    let lon_c_sp = spread_odd(quantize_lon(lon_c));
    let lon_e_sp = spread_odd(quantize_lon(lon_e));

    Ok(Neighbors {
        sw: encode_interleaved(lat_s_sp | lon_w_sp, len),
        s: encode_interleaved(lat_s_sp | lon_c_sp, len),
        se: encode_interleaved(lat_s_sp | lon_e_sp, len),
        w: encode_interleaved(lat_c_sp | lon_w_sp, len),
        e: encode_interleaved(lat_c_sp | lon_e_sp, len),
        nw: encode_interleaved(lat_n_sp | lon_w_sp, len),
        n: encode_interleaved(lat_n_sp | lon_c_sp, len),
        ne: encode_interleaved(lat_n_sp | lon_e_sp, len),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use libm::ldexp;

    fn ref_spread(x: u32) -> u64 {
        let mut new_x = x as u64;
        new_x = (new_x | (new_x << 16)) & 0x0000ffff0000ffff;
        new_x = (new_x | (new_x << 8)) & 0x00ff00ff00ff00ff;
        new_x = (new_x | (new_x << 4)) & 0x0f0f0f0f0f0f0f0f;
        new_x = (new_x | (new_x << 2)) & 0x3333333333333333;
        new_x = (new_x | (new_x << 1)) & 0x5555555555555555;
        new_x
    }

    fn ref_squash(x: u64) -> u32 {
        let mut new_x = x & 0x5555555555555555;
        new_x = (new_x | (new_x >> 1)) & 0x3333333333333333;
        new_x = (new_x | (new_x >> 2)) & 0x0f0f0f0f0f0f0f0f;
        new_x = (new_x | (new_x >> 4)) & 0x00ff00ff00ff00ff;
        new_x = (new_x | (new_x >> 8)) & 0x0000ffff0000ffff;
        new_x = (new_x | (new_x >> 16)) & 0x00000000ffffffff;
        new_x as u32
    }

    fn ref_rem_euclid(x: f64, rhs: f64) -> f64 {
        let r = x % rhs;
        if r < 0.0 {
            r + rhs.abs()
        } else {
            r
        }
    }

    #[test]
    fn error_with_precision_bit_exact_vs_ldexp() {
        for len in 1u32..=12 {
            let bits = len * 5;
            let (lat_err, lon_err) = error_with_precision(bits);
            let lat_bits = bits / 2;
            let lon_bits = bits - lat_bits;
            assert_eq!(
                lat_err.to_bits(),
                ldexp(180.0, -(lat_bits as i32)).to_bits()
            );
            assert_eq!(
                lon_err.to_bits(),
                ldexp(360.0, -(lon_bits as i32)).to_bits()
            );
        }
    }

    #[test]
    fn morton_interleave_deinterleave_parity() {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        for i in 0..4096u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let x = if i == 0 {
                0
            } else if i == 1 {
                u32::MAX
            } else {
                state as u32
            };
            let y = if i == 0 {
                u32::MAX
            } else if i == 1 {
                0
            } else {
                (state >> 32) as u32
            };
            let interleaved = interleave(x, y);
            let ref_interleaved = ref_spread(x) | (ref_spread(y) << 1);
            assert_eq!(interleaved, ref_interleaved);
            assert_eq!(spread(x), ref_spread(x));
            assert_eq!(spread_odd(y), ref_spread(y) << 1);
            assert_eq!(
                deinterleave(interleaved),
                (ref_squash(interleaved), ref_squash(interleaved >> 1))
            );
            assert_eq!(deinterleave(interleaved), (x, y));
        }
    }

    #[test]
    fn neighbors_matches_single_neighbor_and_rem_euclid_everywhere() {
        let mut hashes = alloc::vec::Vec::new();
        for &b in &BASE32_BYTES {
            let ch = b as char;
            let s1 = alloc::format!("{ch}");
            hashes.push(s1);
            let s2 = alloc::format!("{ch}{ch}");
            hashes.push(s2);
            let s12 = alloc::format!("{ch}0000000000{ch}");
            hashes.push(s12);
        }
        for h in [
            "0",
            "z",
            "b",
            "p",
            "u",
            "v",
            "s",
            "9q60y",
            "9q60y60rhs",
            "ww8p1r4t8",
            "2hb",
            "000000000000",
            "zzzzzzzzzzzz",
            "bbbbbbbbbbbb",
            "pppppppppppp",
        ] {
            hashes.push(h.to_string());
        }

        for h in hashes {
            let all = neighbors(&h).unwrap();
            let dirs = [
                (Direction::SW, &all.sw),
                (Direction::S, &all.s),
                (Direction::SE, &all.se),
                (Direction::W, &all.w),
                (Direction::E, &all.e),
                (Direction::NW, &all.nw),
                (Direction::N, &all.n),
                (Direction::NE, &all.ne),
            ];
            let (coord, lon_err, lat_err) = decode(&h).unwrap();
            for (dir, got) in dirs {
                assert_eq!(*got, neighbor(&h, dir).unwrap(), "mismatch on {h} {dir:?}");
                let (dlat, dlng) = dir.to_tuple();
                let ref_coord = Coord {
                    x: ref_rem_euclid((coord.x + 2.0 * lon_err.abs() * dlng) + 180.0, 360.0)
                        - 180.0,
                    y: ref_rem_euclid((coord.y + 2.0 * lat_err.abs() * dlat) + 90.0, 180.0) - 90.0,
                };
                let ref_str: String = encode_iter(ref_coord).unwrap().take(h.len()).collect();
                assert_eq!(*got, ref_str, "rem_euclid ref mismatch on {h} {dir:?}");
            }
        }
    }

    #[test]
    fn decode_error_reports_first_invalid_char() {
        assert!(matches!(
            decode("9q!a"),
            Err(GeohashError::InvalidHashCharacter('!'))
        ));
        assert!(matches!(
            decode("9q60a!"),
            Err(GeohashError::InvalidHashCharacter('a'))
        ));
    }
}
