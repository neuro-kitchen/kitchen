//! Stored sample types of raw files, and half floats (from dspk-ops `base::recording::format`).

/// A stored sample type (little-endian).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dtype {
    I8,
    U8,
    I16,
    U16,
    /// 24-bit signed (Intan, some EEG amplifiers).
    I24,
    I32,
    F16,
    F32,
    F64,
}

impl Dtype {
    /// Bytes of one value.
    pub fn bytes(&self) -> usize {
        match self {
            Dtype::I8 | Dtype::U8 => 1,
            Dtype::I16 | Dtype::U16 | Dtype::F16 => 2,
            Dtype::I24 => 3,
            Dtype::I32 | Dtype::F32 => 4,
            Dtype::F64 => 8,
        }
    }

    /// Its name (`int16`, `float32`).
    pub fn name(&self) -> &'static str {
        match self {
            Dtype::I8 => "int8",
            Dtype::U8 => "uint8",
            Dtype::I16 => "int16",
            Dtype::U16 => "uint16",
            Dtype::I24 => "int24",
            Dtype::I32 => "int32",
            Dtype::F16 => "float16",
            Dtype::F32 => "float32",
            Dtype::F64 => "float64",
        }
    }

    /// `int16`, `i16`, `<i2`, `float32`, `f32`, `<f4`, …
    pub fn parse(name: &str) -> Option<Dtype> {
        Some(match name.trim().to_ascii_lowercase().trim_start_matches(['<', '|']) {
            "int8" | "i8" | "i1" => Dtype::I8,
            "uint8" | "u8" | "u1" => Dtype::U8,
            "int16" | "i16" | "i2" => Dtype::I16,
            "uint16" | "u16" | "u2" => Dtype::U16,
            "int24" | "i24" => Dtype::I24,
            "int32" | "i32" | "i4" => Dtype::I32,
            "float16" | "f16" | "f2" => Dtype::F16,
            "float32" | "f32" | "f4" => Dtype::F32,
            "float64" | "f64" | "f8" => Dtype::F64,
            _ => return None,
        })
    }
}

/// Half-precision bits → f32 (exact).
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let mant = (bits & 0x3ff) as u32;
    let out = match (exp, mant) {
        (0, 0) => sign,
        // Subnormal: normalise
        (0, m) => {
            let shift = m.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | (((m << shift) & 0x3ff) << 13)
        }
        (0x1f, 0) => sign | 0x7f80_0000,
        (0x1f, m) => sign | 0x7fc0_0000 | (m << 13),
        (e, m) => sign | ((e + 112) << 23) | (m << 13),
    };
    f32::from_bits(out)
}
