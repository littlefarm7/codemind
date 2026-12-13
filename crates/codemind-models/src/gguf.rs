//! Minimal GGUF header reader: extracts the metadata needed to estimate memory
//! use and pick inference parameters, without loading tensors.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MetaValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Arrays are summarized by type and length (token lists can be huge).
    Array {
        len: u64,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GgufInfo {
    pub version: u32,
    pub tensor_count: u64,
    pub architecture: String,
    pub name: Option<String>,
    pub context_length: Option<u64>,
    pub block_count: Option<u64>,
    pub embedding_length: Option<u64>,
    pub head_count: Option<u64>,
    pub head_count_kv: Option<u64>,
    pub file_type: Option<u64>,
    pub has_chat_template: bool,
    pub metadata: BTreeMap<String, MetaValue>,
}

impl GgufInfo {
    /// Quantization label from `general.file_type`.
    pub fn quantization(&self) -> Option<&'static str> {
        Some(match self.file_type? {
            0 => "F32",
            1 => "F16",
            2 => "Q4_0",
            3 => "Q4_1",
            7 => "Q8_0",
            8 => "Q5_0",
            9 => "Q5_1",
            10 => "Q2_K",
            11 => "Q3_K_S",
            12 => "Q3_K_M",
            13 => "Q3_K_L",
            14 => "Q4_K_S",
            15 => "Q4_K_M",
            16 => "Q5_K_S",
            17 => "Q5_K_M",
            18 => "Q6_K",
            19 => "IQ2_XXS",
            20 => "IQ2_XS",
            23 => "IQ3_XXS",
            24 => "IQ1_S",
            25 => "IQ4_NL",
            26 => "IQ3_S",
            28 => "IQ2_M",
            29 => "IQ4_XS",
            32 => "BF16",
            _ => return None,
        })
    }

    /// KV cache bytes per token (f16 K and V).
    pub fn kv_bytes_per_token(&self) -> Option<u64> {
        let layers = self.block_count?;
        let emb = self.embedding_length?;
        let heads = self.head_count.unwrap_or(1).max(1);
        let kv_heads = self.head_count_kv.unwrap_or(heads);
        Some(2 * layers * (emb * kv_heads / heads) * 2)
    }
}

const MAX_STR: u64 = 16 * 1024 * 1024;

struct R<T: Read + Seek> {
    r: T,
}

impl<T: Read + Seek> R<T> {
    fn u8(&mut self) -> anyhow::Result<u8> {
        let mut b = [0u8; 1];
        self.r.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn u32(&mut self) -> anyhow::Result<u32> {
        let mut b = [0u8; 4];
        self.r.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> anyhow::Result<u64> {
        let mut b = [0u8; 8];
        self.r.read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn string(&mut self) -> anyhow::Result<String> {
        let n = self.u64()?;
        if n > MAX_STR {
            anyhow::bail!("string GGUF grande demais ({n} bytes)");
        }
        let mut b = vec![0u8; n as usize];
        self.r.read_exact(&mut b)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
    fn skip(&mut self, n: u64) -> anyhow::Result<()> {
        self.r.seek(SeekFrom::Current(n as i64))?;
        Ok(())
    }
    fn scalar_size(t: u32) -> Option<u64> {
        Some(match t {
            0 | 1 | 7 => 1,
            2 | 3 => 2,
            4..=6 => 4,
            10..=12 => 8,
            _ => return None,
        })
    }
    fn value(&mut self, t: u32) -> anyhow::Result<MetaValue> {
        Ok(match t {
            0 => MetaValue::Int(self.u8()? as i64),
            1 => MetaValue::Int(self.u8()? as i8 as i64),
            2 => {
                let mut b = [0u8; 2];
                self.r.read_exact(&mut b)?;
                MetaValue::Int(u16::from_le_bytes(b) as i64)
            }
            3 => {
                let mut b = [0u8; 2];
                self.r.read_exact(&mut b)?;
                MetaValue::Int(i16::from_le_bytes(b) as i64)
            }
            4 => MetaValue::Int(self.u32()? as i64),
            5 => MetaValue::Int(self.u32()? as i32 as i64),
            6 => MetaValue::Float(f32::from_bits(self.u32()?) as f64),
            7 => MetaValue::Bool(self.u8()? != 0),
            8 => MetaValue::Str(self.string()?),
            9 => {
                let et = self.u32()?;
                let len = self.u64()?;
                if let Some(sz) = Self::scalar_size(et) {
                    self.skip(sz * len)?;
                } else if et == 8 {
                    for _ in 0..len {
                        let n = self.u64()?;
                        self.skip(n)?;
                    }
                } else {
                    for _ in 0..len {
                        self.value(et)?;
                    }
                }
                MetaValue::Array { len }
            }
            10 => MetaValue::Int(self.u64()? as i64),
            11 => MetaValue::Int(self.u64()? as i64),
            12 => MetaValue::Float(f64::from_bits(self.u64()?)),
            _ => anyhow::bail!("tipo GGUF desconhecido: {t}"),
        })
    }
}

pub fn read_gguf(path: &Path) -> anyhow::Result<GgufInfo> {
    let f = std::fs::File::open(path)?;
    let mut r = R { r: BufReader::new(f) };
    let mut magic = [0u8; 4];
    r.r.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        anyhow::bail!("{} não é um arquivo GGUF", path.display());
    }
    let version = r.u32()?;
    if !(2..=3).contains(&version) {
        anyhow::bail!("versão GGUF não suportada: {version}");
    }
    let tensor_count = r.u64()?;
    let kv_count = r.u64()?;
    let mut meta = BTreeMap::new();
    for _ in 0..kv_count.min(100_000) {
        let key = r.string()?;
        let t = r.u32()?;
        let v = r.value(t)?;
        meta.insert(key, v);
    }
    let get_s = |k: &str| match meta.get(k) {
        Some(MetaValue::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let get_i = |k: &str| match meta.get(k) {
        Some(MetaValue::Int(i)) if *i >= 0 => Some(*i as u64),
        _ => None,
    };
    let arch = get_s("general.architecture").unwrap_or_default();
    Ok(GgufInfo {
        version,
        tensor_count,
        name: get_s("general.name"),
        context_length: get_i(&format!("{arch}.context_length")),
        block_count: get_i(&format!("{arch}.block_count")),
        embedding_length: get_i(&format!("{arch}.embedding_length")),
        head_count: get_i(&format!("{arch}.attention.head_count")),
        head_count_kv: get_i(&format!("{arch}.attention.head_count_kv")),
        file_type: get_i("general.file_type"),
        has_chat_template: meta.contains_key("tokenizer.chat_template"),
        architecture: arch,
        metadata: meta,
    })
}

/// Write a tiny synthetic GGUF file (used by tests).
#[doc(hidden)]
pub fn write_test_gguf(path: &Path, arch: &str, ctx: u32, layers: u32, emb: u32, heads: u32, kv_heads: u32) -> std::io::Result<()> {
    let mut b: Vec<u8> = vec![];
    b.extend(b"GGUF");
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    let s = |b: &mut Vec<u8>, x: &str| {
        b.extend((x.len() as u64).to_le_bytes());
        b.extend(x.as_bytes());
    };
    let kvs: Vec<(String, u32)> = vec![
        (format!("{arch}.context_length"), ctx),
        (format!("{arch}.block_count"), layers),
        (format!("{arch}.embedding_length"), emb),
        (format!("{arch}.attention.head_count"), heads),
        (format!("{arch}.attention.head_count_kv"), kv_heads),
        ("general.file_type".into(), 15),
    ];
    b.extend((kvs.len() as u64 + 3).to_le_bytes());
    s(&mut b, "general.architecture");
    b.extend(8u32.to_le_bytes());
    s(&mut b, arch);
    s(&mut b, "general.name");
    b.extend(8u32.to_le_bytes());
    s(&mut b, "Test Model");
    // array of strings (tokens)
    s(&mut b, "tokenizer.ggml.tokens");
    b.extend(9u32.to_le_bytes());
    b.extend(8u32.to_le_bytes());
    b.extend(3u64.to_le_bytes());
    for t in ["a", "bb", "ccc"] {
        s(&mut b, t);
    }
    for (k, v) in kvs {
        s(&mut b, &k);
        b.extend(4u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    std::fs::write(path, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_synthetic() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m.gguf");
        write_test_gguf(&p, "qwen2", 32768, 28, 3584, 28, 4).unwrap();
        let i = read_gguf(&p).unwrap();
        assert_eq!(i.architecture, "qwen2");
        assert_eq!(i.name.as_deref(), Some("Test Model"));
        assert_eq!(i.context_length, Some(32768));
        assert_eq!(i.quantization(), Some("Q4_K_M"));
        assert_eq!(i.metadata.get("tokenizer.ggml.tokens"), Some(&MetaValue::Array { len: 3 }));
        // 2 * 28 layers * (3584*4/28=512) * 2 bytes
        assert_eq!(i.kv_bytes_per_token(), Some(2 * 28 * 512 * 2));
        std::fs::write(d.path().join("bad.gguf"), b"nope").unwrap();
        assert!(read_gguf(&d.path().join("bad.gguf")).is_err());
    }
}
