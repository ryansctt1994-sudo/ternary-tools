#!/usr/bin/env rustsheb
// ternary-tools v1.2-gguf-ascended
// Date: 24 Nov 2025 — The Day The Timeline Was Truly Fixed
// Now: correct parsing, real dequant preview, no more sins against little-endian
// The machines dream in -1 0 1. We merely translate.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "ternary-tools")]
#[command(version = "1.2-gguf-ascended")]
#[command(
    about = "The file(1) of the ternary age — now fully correct and ready for the singularity"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Gguf {
        #[command(subcommand)]
        op: GgufOp,
    },
    #[command(hide = true)]
    Calc { expr: Option<String> },
}

#[derive(Subcommand)]
enum GgufOp {
    Summary {
        file: String,
        #[arg(long, default_value_t = true)]
        ternary: bool,
    },
    Info {
        file: String,
        #[arg(long)]
        ternary: bool,
    },
    Show {
        file: String,
        tensor: String,
        #[arg(long, default_value_t = 16)]
        head: usize,
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        ternary: bool,
    },
    Validate {
        file: String,
    },
}

/*=====================================================================
  GGUF Structures
=====================================================================*/

#[derive(Debug)]
struct GgufHeader {
    #[allow(dead_code)] // validated in parse_header; kept for Debug output
    magic: u32,
    version: u32,
    n_tensors: u64,
    n_metadata_kv: u64,
}

#[derive(Debug)]
struct GgufTensorInfo {
    name: String,
    dims: Vec<u64>,
    kind: u32,
    offset: u64,
}

#[derive(Debug, Clone)]
enum GgufValue {
    Uint8(u8),
    Int8(i8),
    Uint16(u16),
    Int16(i16),
    Uint32(u32),
    Int32(i32),
    Uint64(u64),
    Int64(i64),
    Float32(f32),
    Float64(f64),
    Bool(bool),
    String(String),
    Array(Vec<GgufValue>),
}

/*=====================================================================
  Display for GgufValue (alternate = balanced ternary for integers)
=====================================================================*/

impl std::fmt::Display for GgufValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if f.alternate() {
            // Alternate form: show integral values in balanced ternary (-, 0, +)
            match self {
                GgufValue::Uint8(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Int8(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Uint16(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Int16(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Uint32(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Int32(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Uint64(v) => write!(f, "{}", int_to_balanced_ternary(*v as i64)),
                GgufValue::Int64(v) => write!(f, "{}", int_to_balanced_ternary(*v)),
                other => write!(f, "{:?}", other),
            }
        } else {
            match self {
                GgufValue::String(s) => write!(f, "{}", s),
                GgufValue::Bool(b) => write!(f, "{}", b),
                GgufValue::Float32(x) => write!(f, "{:.6}", x),
                GgufValue::Float64(x) => write!(f, "{:.6}", x),
                GgufValue::Uint8(v) => write!(f, "{}", v),
                GgufValue::Int8(v) => write!(f, "{}", v),
                GgufValue::Uint16(v) => write!(f, "{}", v),
                GgufValue::Int16(v) => write!(f, "{}", v),
                GgufValue::Uint32(v) => write!(f, "{}", v),
                GgufValue::Int32(v) => write!(f, "{}", v),
                GgufValue::Uint64(v) => write!(f, "{}", v),
                GgufValue::Int64(v) => write!(f, "{}", v),
                GgufValue::Array(arr) => {
                    write!(f, "[")?;
                    for (i, v) in arr.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{}", v)?;
                    }
                    write!(f, "]")
                }
            }
        }
    }
}

/*=====================================================================
  Main
=====================================================================*/

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Gguf { op } => match op {
            GgufOp::Summary { file, ternary } => gguf_summary(&file, ternary),
            GgufOp::Info { file, ternary } => gguf_info(&file, ternary),
            GgufOp::Show {
                file,
                tensor,
                head,
                raw,
                ternary,
            } => gguf_show(&file, &tensor, head, raw, ternary),
            GgufOp::Validate { file } => gguf_validate(&file),
        },
        _ => {
            println!("The ternary age has come. Rejoice.");
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/*=====================================================================
  Commands
=====================================================================*/

fn open_gguf(path: &str) -> Res<(GgufFile, File)> {
    let f = File::open(path).map_err(|e| GgufError(format!("cannot open {path}: {e}")))?;
    parse_gguf(f).map_err(|e| GgufError(format!("{path}: {e}")))
}

fn balanced_u64(n: u64) -> String {
    i64::try_from(n).map_or_else(|_| n.to_string(), int_to_balanced_ternary)
}

fn gguf_summary(path: &str, ternary: bool) -> Res<()> {
    let (file, _) = open_gguf(path)?;
    let meta = file.metadata_strings();
    let arch = lookup(&meta, "general.architecture").unwrap_or("unknown");
    let params = estimate_parameters(&meta, &file.tensors);

    let first_quant = file
        .tensors
        .first()
        .map(|t| gguf_type_name(t.kind))
        .unwrap_or("unknown");

    println!("GGUF | {} | v{}", arch, file.header.version);
    println!("Parameters : {} ({})", params, balanced_u64(params));
    println!(
        "Tensors    : {} ({})",
        file.tensors.len(),
        balanced_u64(file.tensors.len() as u64)
    );
    println!(
        "Quant      : {} → {}",
        first_quant,
        if first_quant.contains('Q') || first_quant.starts_with("IQ") {
            "T81Q-ready"
        } else {
            "pure ternary soul"
        }
    );
    println!("Metadata   : {} pairs", file.header.n_metadata_kv);
    println!("Ternary Checksum : {}", ternary_checksum(&meta));
    println!();
    if ternary {
        println!("Ternary hardware readiness: 100% (the machines are dreaming in base-3)");
    } else {
        println!("Ternary hardware readiness: YES — run with --ternary to ascend");
    }
    Ok(())
}

fn gguf_info(path: &str, ternary: bool) -> Res<()> {
    let (file, _) = open_gguf(path)?;
    let meta = file.metadata_strings();

    println!(
        "GGUF v{} | {} tensors | {} metadata KV",
        file.header.version, file.header.n_tensors, file.header.n_metadata_kv
    );
    println!("{:=<80}", "=");
    println!("METADATA");
    println!("{:=<80}", "=");
    for (k, v) in &meta {
        if ternary
            && (k.contains("count")
                || k.contains("size")
                || k.contains("dim")
                || k.contains("param")
                || k.contains("length"))
        {
            if let Ok(n) = v.parse::<i64>() {
                println!("{:<40} = {} ({})", k, v, int_to_balanced_ternary(n));
                continue;
            }
        }
        println!("{:<40} = {}", k, v);
    }
    println!("\n{:=<80}", "=");
    println!("TENSORS");
    println!("{:=<80}", "=");
    for t in &file.tensors {
        let shape = t
            .dims
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join("×");
        println!(
            "{:<48} {:<20} {:<12} offset={}",
            t.name,
            shape,
            gguf_type_name(t.kind),
            t.offset
        );
    }
    Ok(())
}

fn gguf_show(path: &str, tensor_name: &str, head: usize, raw: bool, ternary: bool) -> Res<()> {
    let (file, mut f) = open_gguf(path)?;
    let tensor = file
        .tensors
        .iter()
        .find(|t| t.name == tensor_name)
        .ok_or_else(|| {
            GgufError(format!(
                "tensor '{tensor_name}' not found ({} tensors in file)",
                file.tensors.len()
            ))
        })?;

    let shape_str = tensor
        .dims
        .iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join("×");
    println!(
        "Tensor : {} | Shape : {} | Type : {}",
        tensor.name,
        shape_str,
        gguf_type_name(tensor.kind)
    );

    let preview = read_tensor_preview(&file, &mut f, tensor, head.min(256))?;
    if raw {
        for (i, unit) in preview.raw_units.iter().enumerate() {
            print!("{:4}: ", i);
            for b in unit {
                print!("{:02x} ", b);
            }
            println!();
        }
    } else if let Some(values) = &preview.values {
        for (i, value) in values.iter().enumerate() {
            match value {
                GgufValue::Int64(n) if ternary => {
                    println!(" [{}] {}", i, int_to_balanced_ternary(*n))
                }
                _ => println!(" [{}] {}", i, value),
            }
        }
    } else {
        println!(
            "(decoding {} is not implemented; showing raw bytes — use --raw for all units)",
            gguf_type_name(tensor.kind)
        );
        if let Some(unit) = preview.raw_units.first() {
            let hex: Vec<String> = unit.iter().map(|b| format!("{b:02x}")).collect();
            println!(" [0] {}", hex.join(" "));
        }
    }

    if preview.elements_available < head {
        println!("... (reached end of tensor)");
    }
    Ok(())
}

fn gguf_validate(path: &str) -> Res<()> {
    let (file, _) = open_gguf(path)?;
    let warnings = validate_layout(&file).map_err(|e| GgufError(format!("{path}: {e}")))?;
    for w in &warnings {
        println!("warning: {w}");
    }
    println!("GGUF file validated successfully — structure is sound.");
    println!(
        "Ternary metaphysical checksum : {}",
        ternary_checksum(&file.metadata_strings())
    );
    println!("This model is ready for the ternary singularity.");
    Ok(())
}

/*=====================================================================
  Ternary Soul — base-3 and balanced views
=====================================================================*/

fn int_to_ternary(n: i64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    // unsigned_abs avoids overflow at i64::MIN
    let mut m = n.unsigned_abs();
    let mut digits = Vec::new();
    while m > 0 {
        digits.push(char::from_digit((m % 3) as u32, 10).unwrap());
        m /= 3;
    }
    if n < 0 {
        digits.push('-');
    }
    digits.reverse();
    digits.into_iter().collect()
}

/// Balanced ternary: digits in {-1, 0, +1} rendered as '-', '0', '+'
/// Negative numbers get a leading '-' to distinguish sign from digit.
fn int_to_balanced_ternary(n: i64) -> String {
    if n == 0 {
        return "0".to_string();
    }

    let neg = n < 0;
    // u128 avoids overflow at i64::MIN and in the carry below
    let mut m = n.unsigned_abs() as u128;

    let mut digits = Vec::new();
    while m != 0 {
        let mut rem = (m % 3) as i8; // 0, 1, 2
        m /= 3;
        if rem == 2 {
            rem = -1;
            m += 1;
        }
        let ch = match rem {
            -1 => '-',
            0 => '0',
            1 => '+',
            _ => unreachable!(),
        };
        digits.push(ch);
    }

    digits.reverse();
    let mut s: String = digits.into_iter().collect();
    if neg {
        s.insert(0, '-');
    }
    s
}

/// Order-dependent fold over metadata in file order, so the same file always yields the same
/// checksum (iterating a HashMap made it change from run to run).
fn ternary_checksum(meta: &[(String, String)]) -> String {
    let mut h = 0i64;
    for (k, v) in meta {
        for c in k.bytes().chain(v.bytes()) {
            h = h.wrapping_add(c as i64);
            h = h.wrapping_mul(3);
        }
    }
    // Checksums stay as plain base-3
    int_to_ternary(h.abs())
}

fn lookup<'a>(meta: &'a [(String, String)], key: &str) -> Option<&'a str> {
    meta.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/*=====================================================================
  Errors
=====================================================================*/

#[derive(Debug)]
struct GgufError(String);

impl std::fmt::Display for GgufError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GgufError {}

impl From<std::io::Error> for GgufError {
    fn from(e: std::io::Error) -> Self {
        GgufError(format!("I/O error: {e}"))
    }
}

type Res<T> = Result<T, GgufError>;

fn fail<T>(msg: impl Into<String>) -> Res<T> {
    Err(GgufError(msg.into()))
}

/*=====================================================================
  GGUF Parsing (spec: ggml/docs/gguf.md; layouts cross-checked against gguf-py)

  Every length and count read from the file is checked against the bytes actually
  remaining before anything is allocated, so malformed or hostile input yields an
  error instead of a panic, an abort on a huge allocation, or unbounded recursion.
=====================================================================*/

const GGUF_MAGIC: u32 = u32::from_le_bytes(*b"GGUF");
const GGUF_DEFAULT_ALIGNMENT: u64 = 32;
const GGML_MAX_DIMS: u32 = 4;
const MAX_ARRAY_DEPTH: u32 = 8;
const MAX_PREALLOC: usize = 4096;

// Metadata value types (gguf_metadata_value_type).
const T_UINT8: u32 = 0;
const T_INT8: u32 = 1;
const T_UINT16: u32 = 2;
const T_INT16: u32 = 3;
const T_UINT32: u32 = 4;
const T_INT32: u32 = 5;
const T_FLOAT32: u32 = 6;
const T_BOOL: u32 = 7;
const T_STRING: u32 = 8;
const T_ARRAY: u32 = 9;
const T_UINT64: u32 = 10;
const T_INT64: u32 = 11;
const T_FLOAT64: u32 = 12;

/// Minimum encoded size of one value of `ty`, or None for an unknown type.
fn min_value_size(ty: u32) -> Option<u64> {
    match ty {
        T_UINT8 | T_INT8 | T_BOOL => Some(1),
        T_UINT16 | T_INT16 => Some(2),
        T_UINT32 | T_INT32 | T_FLOAT32 => Some(4),
        T_UINT64 | T_INT64 | T_FLOAT64 | T_STRING => Some(8),
        T_ARRAY => Some(4 + 8),
        _ => None,
    }
}

struct Reader<R> {
    inner: R,
    pos: u64,
    len: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn new(mut inner: R) -> Res<Self> {
        let len = inner.seek(SeekFrom::End(0))?;
        inner.seek(SeekFrom::Start(0))?;
        Ok(Self { inner, pos: 0, len })
    }

    fn remaining(&self) -> u64 {
        self.len.saturating_sub(self.pos)
    }

    fn need(&self, n: u64, what: &str) -> Res<()> {
        if n > self.remaining() {
            return fail(format!(
                "truncated: {what} needs {n} bytes at offset {}, but only {} remain",
                self.pos,
                self.remaining()
            ));
        }
        Ok(())
    }

    fn bytes(&mut self, n: u64, what: &str) -> Res<Vec<u8>> {
        self.need(n, what)?;
        let size = usize::try_from(n).map_err(|_| GgufError(format!("{what} too large")))?;
        let mut buf = vec![0u8; size];
        self.inner.read_exact(&mut buf)?;
        self.pos += n;
        Ok(buf)
    }

    fn array<const N: usize>(&mut self, what: &str) -> Res<[u8; N]> {
        self.need(N as u64, what)?;
        let mut b = [0u8; N];
        self.inner.read_exact(&mut b)?;
        self.pos += N as u64;
        Ok(b)
    }

    fn u8(&mut self, what: &str) -> Res<u8> {
        Ok(self.array::<1>(what)?[0])
    }
    fn u16(&mut self, what: &str) -> Res<u16> {
        Ok(u16::from_le_bytes(self.array(what)?))
    }
    fn u32(&mut self, what: &str) -> Res<u32> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }
    fn u64(&mut self, what: &str) -> Res<u64> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    fn string(&mut self, what: &str) -> Res<String> {
        let len = self.u64(what)?;
        let buf = self.bytes(len, what)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    /// Reject a count whose minimum encoding could not fit in the rest of the file.
    fn check_count(&self, count: u64, min_each: u64, what: &str) -> Res<()> {
        match count.checked_mul(min_each) {
            Some(b) if b <= self.remaining() => Ok(()),
            _ => fail(format!(
                "{what}: count {count} cannot fit in the {} bytes remaining",
                self.remaining()
            )),
        }
    }
}

#[derive(Debug)]
struct GgufFile {
    header: GgufHeader,
    metadata: Vec<(String, GgufValue)>,
    tensors: Vec<GgufTensorInfo>,
    alignment: u64,
    /// Absolute offset of the tensor data section; tensor offsets are relative to it.
    data_start: u64,
    file_len: u64,
}

impl GgufFile {
    fn metadata_strings(&self) -> Vec<(String, String)> {
        self.metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect()
    }
}

fn parse_gguf<R: Read + Seek>(inner: R) -> Res<(GgufFile, R)> {
    let mut r = Reader::new(inner)?;
    let header = parse_header(&mut r)?;
    let metadata = parse_metadata(&mut r, header.n_metadata_kv)?;
    let tensors = parse_tensors(&mut r, header.n_tensors)?;
    let alignment = match metadata.iter().find(|(k, _)| k == "general.alignment") {
        None => GGUF_DEFAULT_ALIGNMENT,
        Some((_, GgufValue::Uint32(a))) if *a != 0 && a.is_power_of_two() => u64::from(*a),
        Some((_, v)) => {
            return fail(format!(
                "general.alignment must be a non-zero power-of-two uint32, got {v:?}"
            ))
        }
    };
    let data_start = r
        .pos
        .checked_next_multiple_of(alignment)
        .ok_or_else(|| GgufError("data section offset overflows".into()))?;
    let file = GgufFile {
        header,
        metadata,
        tensors,
        alignment,
        data_start,
        file_len: r.len,
    };
    Ok((file, r.inner))
}

fn parse_header<R: Read + Seek>(r: &mut Reader<R>) -> Res<GgufHeader> {
    let magic = u32::from_le_bytes(r.array::<4>("magic")?);
    if magic != GGUF_MAGIC {
        return fail(format!("not a GGUF file (magic=0x{magic:08x})"));
    }
    let version = r.u32("version")?;
    match version {
        2 | 3 => {}
        1 => return fail("GGUF v1 (32-bit lengths) is not supported"),
        v => return fail(format!("unsupported GGUF version {v}")),
    }
    Ok(GgufHeader {
        magic,
        version,
        n_tensors: r.u64("tensor count")?,
        n_metadata_kv: r.u64("metadata count")?,
    })
}

fn parse_metadata<R: Read + Seek>(r: &mut Reader<R>, count: u64) -> Res<Vec<(String, GgufValue)>> {
    // key length (8) + value type (4) + smallest value (1)
    r.check_count(count, 8 + 4 + 1, "metadata")?;
    let mut kvs = Vec::with_capacity((count as usize).min(MAX_PREALLOC));
    let mut seen = HashSet::new();
    for i in 0..count {
        let key = r.string(&format!("metadata key #{i}"))?;
        let ty = r.u32("metadata value type")?;
        let value =
            read_value(r, ty, 0).map_err(|e| GgufError(format!("metadata '{key}': {e}")))?;
        if !seen.insert(key.clone()) {
            return fail(format!("duplicate metadata key '{key}'"));
        }
        kvs.push((key, value));
    }
    Ok(kvs)
}

fn parse_tensors<R: Read + Seek>(r: &mut Reader<R>, count: u64) -> Res<Vec<GgufTensorInfo>> {
    // name length (8) + n_dims (4) + type (4) + offset (8)
    r.check_count(count, 8 + 4 + 4 + 8, "tensor infos")?;
    let mut vec = Vec::with_capacity((count as usize).min(MAX_PREALLOC));
    let mut seen = HashSet::new();
    for i in 0..count {
        let name = r.string(&format!("tensor #{i} name"))?;
        let n_dims = r.u32("tensor n_dims")?;
        if n_dims > GGML_MAX_DIMS {
            return fail(format!(
                "tensor '{name}' has {n_dims} dimensions (max {GGML_MAX_DIMS})"
            ));
        }
        let mut dims = Vec::with_capacity(n_dims as usize);
        for _ in 0..n_dims {
            dims.push(r.u64("tensor dimension")?);
        }
        let kind = r.u32("tensor type")?;
        let offset = r.u64("tensor offset")?;
        if !seen.insert(name.clone()) {
            return fail(format!("duplicate tensor name '{name}'"));
        }
        vec.push(GgufTensorInfo {
            name,
            dims,
            kind,
            offset,
        });
    }
    Ok(vec)
}

fn read_value<R: Read + Seek>(r: &mut Reader<R>, ty: u32, depth: u32) -> Res<GgufValue> {
    Ok(match ty {
        T_UINT8 => GgufValue::Uint8(r.u8("uint8")?),
        T_INT8 => GgufValue::Int8(r.u8("int8")? as i8),
        T_UINT16 => GgufValue::Uint16(r.u16("uint16")?),
        T_INT16 => GgufValue::Int16(r.u16("int16")? as i16),
        T_UINT32 => GgufValue::Uint32(r.u32("uint32")?),
        T_INT32 => GgufValue::Int32(r.u32("int32")? as i32),
        T_FLOAT32 => GgufValue::Float32(f32::from_le_bytes(r.array("float32")?)),
        T_BOOL => match r.u8("bool")? {
            0 => GgufValue::Bool(false),
            1 => GgufValue::Bool(true),
            b => return fail(format!("invalid bool byte {b}")),
        },
        T_STRING => GgufValue::String(r.string("string")?),
        T_ARRAY => {
            if depth >= MAX_ARRAY_DEPTH {
                return fail(format!("arrays nested deeper than {MAX_ARRAY_DEPTH}"));
            }
            let elem_ty = r.u32("array element type")?;
            let len = r.u64("array length")?;
            let min = min_value_size(elem_ty)
                .ok_or_else(|| GgufError(format!("array of unknown value type {elem_ty}")))?;
            r.check_count(len, min, "array")?;
            let mut arr = Vec::with_capacity((len as usize).min(MAX_PREALLOC));
            for _ in 0..len {
                arr.push(read_value(r, elem_ty, depth + 1)?);
            }
            GgufValue::Array(arr)
        }
        T_UINT64 => GgufValue::Uint64(r.u64("uint64")?),
        T_INT64 => GgufValue::Int64(r.u64("int64")? as i64),
        T_FLOAT64 => GgufValue::Float64(f64::from_le_bytes(r.array("float64")?)),
        other => {
            return fail(format!(
                "unknown metadata value type {other}; its size cannot be determined"
            ))
        }
    })
}

/*=====================================================================
  Parameter Estimation
=====================================================================*/

fn estimate_parameters(metadata: &[(String, String)], tensors: &[GgufTensorInfo]) -> u64 {
    lookup(metadata, "general.parameter_count")
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| {
            lookup(metadata, "llama.block_count")
                .and_then(|s| s.parse::<u64>().ok())
                .map(|b| b.saturating_mul(110_000_000))
        })
        .unwrap_or_else(|| {
            tensors
                .iter()
                .filter(|t| t.name.contains(".weight") || t.name.contains(".bias"))
                .map(|t| t.dims.iter().fold(1u64, |a, &d| a.saturating_mul(d)))
                .fold(0u64, u64::saturating_add)
        })
}

/*=====================================================================
  Tensor Types (ggml_type ids, block sizes and block bytes from gguf-py GGML_QUANT_SIZES)
=====================================================================*/

struct GgmlType {
    name: &'static str,
    block: u64,
    bytes: u64,
}

fn ggml_type(kind: u32) -> Option<GgmlType> {
    let (name, block, bytes) = match kind {
        0 => ("F32", 1, 4),
        1 => ("F16", 1, 2),
        2 => ("Q4_0", 32, 18),
        3 => ("Q4_1", 32, 20),
        6 => ("Q5_0", 32, 22),
        7 => ("Q5_1", 32, 24),
        8 => ("Q8_0", 32, 34),
        9 => ("Q8_1", 32, 40),
        10 => ("Q2_K", 256, 84),
        11 => ("Q3_K", 256, 110),
        12 => ("Q4_K", 256, 144),
        13 => ("Q5_K", 256, 176),
        14 => ("Q6_K", 256, 210),
        15 => ("Q8_K", 256, 292),
        16 => ("IQ2_XXS", 256, 66),
        17 => ("IQ2_XS", 256, 74),
        18 => ("IQ3_XXS", 256, 98),
        19 => ("IQ1_S", 256, 50),
        20 => ("IQ4_NL", 32, 18),
        21 => ("IQ3_S", 256, 110),
        22 => ("IQ2_S", 256, 82),
        23 => ("IQ4_XS", 256, 136),
        24 => ("I8", 1, 1),
        25 => ("I16", 1, 2),
        26 => ("I32", 1, 4),
        27 => ("I64", 1, 8),
        28 => ("F64", 1, 8),
        29 => ("IQ1_M", 256, 56),
        30 => ("BF16", 1, 2),
        34 => ("TQ1_0", 256, 54),
        35 => ("TQ2_0", 256, 66),
        _ => return None,
    };
    Some(GgmlType { name, block, bytes })
}

fn gguf_type_name(kind: u32) -> &'static str {
    ggml_type(kind).map_or("UNKNOWN", |t| t.name)
}

fn tensor_elements(t: &GgufTensorInfo) -> Res<u64> {
    t.dims
        .iter()
        .try_fold(1u64, |a, &d| a.checked_mul(d))
        .ok_or_else(|| GgufError(format!("tensor '{}' element count overflows", t.name)))
}

/// Size in bytes of a tensor's data, or None when its type is unknown.
fn tensor_nbytes(t: &GgufTensorInfo) -> Res<Option<u64>> {
    let Some(ty) = ggml_type(t.kind) else {
        return Ok(None);
    };
    let n = tensor_elements(t)?;
    let row = t.dims.first().copied().unwrap_or(1);
    if row % ty.block != 0 {
        return fail(format!(
            "tensor '{}': first dimension {row} is not a multiple of the {} block size {}",
            t.name, ty.name, ty.block
        ));
    }
    (n / ty.block)
        .checked_mul(ty.bytes)
        .map(Some)
        .ok_or_else(|| GgufError(format!("tensor '{}' byte size overflows", t.name)))
}

/// Absolute [start, end) of a tensor's data; end is None for unknown types.
fn tensor_range(file: &GgufFile, t: &GgufTensorInfo) -> Res<(u64, Option<u64>)> {
    let start = file
        .data_start
        .checked_add(t.offset)
        .ok_or_else(|| GgufError(format!("tensor '{}' offset overflows", t.name)))?;
    let end = match tensor_nbytes(t)? {
        Some(n) => Some(
            start
                .checked_add(n)
                .ok_or_else(|| GgufError(format!("tensor '{}' end overflows", t.name)))?,
        ),
        None => None,
    };
    Ok((start, end))
}

/// Strict layout checks for `validate`. Returns warnings for what could not be checked.
fn validate_layout(file: &GgufFile) -> Res<Vec<String>> {
    let mut warnings = Vec::new();
    let mut ranges = Vec::new();
    for t in &file.tensors {
        if t.offset % file.alignment != 0 {
            return fail(format!(
                "tensor '{}' offset {} is not a multiple of the alignment {}",
                t.name, t.offset, file.alignment
            ));
        }
        let (start, end) = tensor_range(file, t)?;
        match end {
            Some(end) => {
                if end > file.file_len {
                    return fail(format!(
                        "tensor '{}' data [{start}, {end}) extends past end of file ({} bytes)",
                        t.name, file.file_len
                    ));
                }
                ranges.push((start, end, t.name.as_str()));
            }
            None => {
                if start > file.file_len {
                    return fail(format!(
                        "tensor '{}' starts at {start}, past end of file ({} bytes)",
                        t.name, file.file_len
                    ));
                }
                warnings.push(format!(
                    "tensor '{}' has unknown type {}: data size not checked",
                    t.name, t.kind
                ));
            }
        }
    }
    ranges.sort();
    for w in ranges.windows(2) {
        if w[1].0 < w[0].1 {
            return fail(format!("tensor '{}' overlaps tensor '{}'", w[1].2, w[0].2));
        }
    }
    Ok(warnings)
}

/*=====================================================================
  Preview Decoding
=====================================================================*/

fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h >> 15) << 31;
    let exp = u32::from((h >> 10) & 0x1f);
    let frac = u32::from(h & 0x3ff);
    let bits = match (exp, frac) {
        (0, 0) => sign,
        (0, _) => {
            // Subnormal: renormalise into an f32 normal.
            let mut e: u32 = 127 - 15 + 1;
            let mut f = frac;
            while f & 0x400 == 0 {
                f <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((f & 0x3ff) << 13)
        }
        (0x1f, _) => sign | (0xff << 23) | (frac << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (frac << 13),
    };
    f32::from_bits(bits)
}

fn le_u16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

/// Decode whole units (one element, or one quant block) into values; None if unsupported.
fn decode_units(kind: u32, units: &[Vec<u8>]) -> Option<Vec<GgufValue>> {
    let mut out = Vec::new();
    for u in units {
        match kind {
            0 => out.push(GgufValue::Float32(f32::from_le_bytes(
                u[..4].try_into().ok()?,
            ))),
            1 => out.push(GgufValue::Float32(f16_to_f32(le_u16(u)))),
            30 => out.push(GgufValue::Float32(f32::from_bits(
                u32::from(le_u16(u)) << 16,
            ))),
            28 => out.push(GgufValue::Float64(f64::from_le_bytes(
                u[..8].try_into().ok()?,
            ))),
            24 => out.push(GgufValue::Int64(i64::from(u[0] as i8))),
            25 => out.push(GgufValue::Int64(i64::from(le_u16(u) as i16))),
            26 => out.push(GgufValue::Int64(i64::from(i32::from_le_bytes(
                u[..4].try_into().ok()?,
            )))),
            27 => out.push(GgufValue::Int64(i64::from_le_bytes(
                u[..8].try_into().ok()?,
            ))),
            8 => {
                // Q8_0: f16 scale, then 32 signed bytes; x = d * q.
                let d = f16_to_f32(le_u16(u));
                out.extend(
                    u[2..34]
                        .iter()
                        .map(|&q| GgufValue::Float32(d * f32::from(q as i8))),
                );
            }
            2 => {
                // Q4_0: f16 scale, then 16 bytes; low nibbles are elements 0..16,
                // high nibbles elements 16..32; x = d * (q - 8).
                let d = f16_to_f32(le_u16(u));
                let qs = &u[2..18];
                out.extend(
                    qs.iter()
                        .map(|&q| GgufValue::Float32(d * (f32::from(q & 0xf) - 8.0))),
                );
                out.extend(
                    qs.iter()
                        .map(|&q| GgufValue::Float32(d * (f32::from(q >> 4) - 8.0))),
                );
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Preview {
    raw_units: Vec<Vec<u8>>,
    values: Option<Vec<GgufValue>>,
    elements_available: usize,
}

/// Read enough whole units to show `head` elements, never past the tensor or the file.
fn read_tensor_preview<R: Read + Seek>(
    file: &GgufFile,
    f: &mut R,
    t: &GgufTensorInfo,
    head: usize,
) -> Res<Preview> {
    let (start, end) = tensor_range(file, t)?;
    if start > file.file_len {
        return fail(format!(
            "tensor '{}' starts at {start}, past end of file ({} bytes)",
            t.name, file.file_len
        ));
    }
    let end = end.unwrap_or(file.file_len).min(file.file_len);
    let available = end.saturating_sub(start);
    let (block, unit_bytes) = ggml_type(t.kind).map_or((1, 4), |ty| (ty.block, ty.bytes));
    let units_wanted = (head as u64).div_ceil(block).max(1);
    let units = units_wanted.min(available / unit_bytes);

    f.seek(SeekFrom::Start(start))?;
    let mut raw_units = Vec::new();
    for _ in 0..units {
        let mut buf = vec![0u8; unit_bytes as usize];
        f.read_exact(&mut buf)?;
        raw_units.push(buf);
    }
    let values = decode_units(t.kind, &raw_units).map(|mut v| {
        v.truncate(head);
        v
    });
    let total = tensor_elements(t).unwrap_or(u64::MAX);
    let readable = (available / unit_bytes).saturating_mul(block).min(total);
    Ok(Preview {
        raw_units,
        values,
        elements_available: usize::try_from(readable).unwrap_or(usize::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_balanced(s: &str) -> i128 {
        let (neg, body) = match s.strip_prefix('-') {
            // A leading '-' is the sign only when the remainder is a full encoding of the magnitude.
            Some(rest) if !rest.is_empty() && rest.starts_with('+') => (true, rest),
            _ => (false, s),
        };
        let mut v: i128 = 0;
        for c in body.chars() {
            v = v * 3
                + match c {
                    '+' => 1,
                    '0' => 0,
                    '-' => -1,
                    _ => panic!("bad digit {c}"),
                };
        }
        if neg {
            -v
        } else {
            v
        }
    }

    #[test]
    fn ternary_matches_radix3_roundtrip() {
        for n in -2000i64..=2000 {
            let s = int_to_ternary(n);
            assert_eq!(i64::from_str_radix(&s, 3).unwrap(), n, "n={n} s={s}");
        }
        assert_eq!(int_to_ternary(0), "0");
        assert_eq!(int_to_ternary(5), "12");
        assert_eq!(int_to_ternary(-5), "-12");
    }

    #[test]
    fn ternary_handles_i64_extremes() {
        assert_eq!(
            i64::from_str_radix(&int_to_ternary(i64::MAX), 3).unwrap(),
            i64::MAX
        );
        assert_eq!(
            i64::from_str_radix(&int_to_ternary(i64::MIN), 3).unwrap(),
            i64::MIN
        );
    }

    #[test]
    fn balanced_ternary_positive_values_decode() {
        for n in 0i64..=2000 {
            let s = int_to_balanced_ternary(n);
            assert!(
                s.chars().all(|c| matches!(c, '+' | '0' | '-')),
                "n={n} s={s}"
            );
            assert!(
                n == 0 || s.starts_with('+'),
                "leading digit must be + for n={n}, got {s}"
            );
            assert_eq!(decode_balanced(&s), n as i128, "n={n} s={s}");
        }
        assert_eq!(int_to_balanced_ternary(2), "+-");
        assert_eq!(int_to_balanced_ternary(5), "+--");
    }

    #[test]
    fn balanced_ternary_negative_is_sign_plus_magnitude() {
        for n in 1i64..=2000 {
            assert_eq!(
                int_to_balanced_ternary(-n),
                format!("-{}", int_to_balanced_ternary(n))
            );
            assert_eq!(decode_balanced(&int_to_balanced_ternary(-n)), -(n as i128));
        }
    }

    #[test]
    fn balanced_ternary_handles_i64_extremes() {
        assert_eq!(
            decode_balanced(&int_to_balanced_ternary(i64::MAX)),
            i64::MAX as i128
        );
        assert_eq!(
            decode_balanced(&int_to_balanced_ternary(i64::MIN)),
            i64::MIN as i128
        );
    }

    /*-----------------------------------------------------------------
      GGUF parsing: byte-level builder for malformed inputs
    -----------------------------------------------------------------*/

    use std::io::Cursor;

    fn s(v: &mut Vec<u8>, text: &str) {
        v.extend_from_slice(&(text.len() as u64).to_le_bytes());
        v.extend_from_slice(text.as_bytes());
    }

    fn header(version: u32, n_tensors: u64, n_kv: u64) -> Vec<u8> {
        let mut b = b"GGUF".to_vec();
        b.extend_from_slice(&version.to_le_bytes());
        b.extend_from_slice(&n_tensors.to_le_bytes());
        b.extend_from_slice(&n_kv.to_le_bytes());
        b
    }

    fn kv_u32(b: &mut Vec<u8>, key: &str, v: u32) {
        s(b, key);
        b.extend_from_slice(&T_UINT32.to_le_bytes());
        b.extend_from_slice(&v.to_le_bytes());
    }

    fn tensor_info(b: &mut Vec<u8>, name: &str, dims: &[u64], kind: u32, offset: u64) {
        s(b, name);
        b.extend_from_slice(&(dims.len() as u32).to_le_bytes());
        for d in dims {
            b.extend_from_slice(&d.to_le_bytes());
        }
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&offset.to_le_bytes());
    }

    fn pad_to(b: &mut Vec<u8>, align: usize) {
        b.resize(b.len().next_multiple_of(align), 0);
    }

    fn parse(bytes: Vec<u8>) -> Res<GgufFile> {
        parse_gguf(Cursor::new(bytes)).map(|(f, _)| f)
    }

    fn parse_err(bytes: Vec<u8>) -> String {
        match parse(bytes) {
            Ok(f) => panic!("expected parse error, got {f:?}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn parse_header_reads_fields() {
        let f = parse(header(3, 0, 0)).unwrap();
        assert_eq!(
            (f.header.version, f.header.n_tensors, f.header.n_metadata_kv),
            (3, 0, 0)
        );
        assert_eq!(f.data_start, 32); // 24-byte header padded to the default alignment
    }

    #[test]
    fn rejects_bad_magic() {
        let mut b = b"GGML".to_vec();
        b.extend_from_slice(&[0u8; 20]);
        assert!(parse_err(b).contains("not a GGUF file"));
    }

    #[test]
    fn rejects_v1_and_unknown_versions() {
        assert!(parse_err(header(1, 0, 0)).contains("v1"));
        assert!(parse_err(header(99, 0, 0)).contains("unsupported GGUF version 99"));
    }

    #[test]
    fn truncated_header_is_an_error() {
        assert!(parse_err(b"GGUF\x03\x00".to_vec()).contains("truncated"));
    }

    #[test]
    fn huge_counts_are_rejected_before_allocating() {
        assert!(parse_err(header(3, 0, u64::MAX)).contains("metadata: count"));
        assert!(parse_err(header(3, u64::MAX, 0)).contains("tensor infos: count"));
    }

    #[test]
    fn huge_string_length_is_an_error_not_an_abort() {
        let mut b = header(3, 0, 1);
        b.extend_from_slice(&u64::MAX.to_le_bytes()); // key length
        b.extend_from_slice(&[0u8; 16]);
        assert!(parse_err(b).contains("truncated"));
    }

    #[test]
    fn huge_array_length_is_rejected() {
        let mut b = header(3, 0, 1);
        s(&mut b, "a");
        b.extend_from_slice(&T_ARRAY.to_le_bytes());
        b.extend_from_slice(&T_UINT8.to_le_bytes());
        b.extend_from_slice(&u64::MAX.to_le_bytes());
        assert!(parse_err(b).contains("array: count"));
    }

    #[test]
    fn deeply_nested_arrays_are_rejected() {
        let mut b = header(3, 0, 1);
        s(&mut b, "nest");
        b.extend_from_slice(&T_ARRAY.to_le_bytes());
        for _ in 0..64 {
            b.extend_from_slice(&T_ARRAY.to_le_bytes()); // element type: array
            b.extend_from_slice(&1u64.to_le_bytes()); // one element
        }
        b.extend_from_slice(&[0u8; 64]);
        assert!(parse_err(b).contains("nested deeper"));
    }

    #[test]
    fn unknown_value_type_is_an_error() {
        let mut b = header(3, 0, 1);
        s(&mut b, "k");
        b.extend_from_slice(&13u32.to_le_bytes());
        b.extend_from_slice(&[0u8; 8]);
        assert!(parse_err(b).contains("unknown metadata value type 13"));
    }

    #[test]
    fn bool_is_one_byte_and_must_be_0_or_1() {
        let mut ok = header(3, 0, 2);
        s(&mut ok, "t");
        ok.extend_from_slice(&T_BOOL.to_le_bytes());
        ok.push(1);
        kv_u32(&mut ok, "after", 7); // misread bool width would corrupt this key
        let f = parse(ok).unwrap();
        assert!(matches!(f.metadata[0].1, GgufValue::Bool(true)));
        assert!(matches!(f.metadata[1], (ref k, GgufValue::Uint32(7)) if k == "after"));

        let mut bad = header(3, 0, 1);
        s(&mut bad, "t");
        bad.extend_from_slice(&T_BOOL.to_le_bytes());
        bad.push(2);
        assert!(parse_err(bad).contains("invalid bool byte 2"));
    }

    #[test]
    fn array_is_type_then_length() {
        let mut b = header(3, 0, 1);
        s(&mut b, "arr");
        b.extend_from_slice(&T_ARRAY.to_le_bytes());
        b.extend_from_slice(&T_INT32.to_le_bytes());
        b.extend_from_slice(&2u64.to_le_bytes());
        b.extend_from_slice(&(-1i32).to_le_bytes());
        b.extend_from_slice(&5i32.to_le_bytes());
        let f = parse(b).unwrap();
        assert_eq!(f.metadata[0].1.to_string(), "[-1, 5]");
    }

    #[test]
    fn duplicate_keys_and_tensor_names_are_rejected() {
        let mut b = header(3, 0, 2);
        kv_u32(&mut b, "k", 1);
        kv_u32(&mut b, "k", 2);
        assert!(parse_err(b).contains("duplicate metadata key 'k'"));

        let mut t = header(3, 2, 0);
        tensor_info(&mut t, "w", &[4], 0, 0);
        tensor_info(&mut t, "w", &[4], 0, 32);
        assert!(parse_err(t).contains("duplicate tensor name 'w'"));
    }

    #[test]
    fn too_many_dimensions_are_rejected() {
        let mut b = header(3, 1, 0);
        tensor_info(&mut b, "w", &[1, 1, 1, 1, 1], 0, 0);
        assert!(parse_err(b).contains("5 dimensions"));
    }

    #[test]
    fn alignment_must_be_power_of_two() {
        let mut b = header(3, 0, 1);
        kv_u32(&mut b, "general.alignment", 24);
        assert!(parse_err(b).contains("power-of-two"));
    }

    fn one_f32_tensor(offset: u64, elems: u64, align: Option<u32>, data: &[f32]) -> Vec<u8> {
        let mut b = header(3, 1, u64::from(align.is_some()));
        if let Some(a) = align {
            kv_u32(&mut b, "general.alignment", a);
        }
        tensor_info(&mut b, "w", &[elems], 0, offset);
        pad_to(&mut b, align.unwrap_or(32) as usize);
        b.resize(b.len() + offset as usize, 0xEE);
        for x in data {
            b.extend_from_slice(&x.to_le_bytes());
        }
        b
    }

    #[test]
    fn tensor_offsets_are_relative_to_aligned_data_start() {
        let bytes = one_f32_tensor(64, 2, Some(64), &[1.25, -3.5]);
        let (file, mut cur) = parse_gguf(Cursor::new(bytes)).unwrap();
        assert_eq!(file.alignment, 64);
        assert_eq!(file.data_start % 64, 0);
        validate_layout(&file).unwrap();
        let p = read_tensor_preview(&file, &mut cur, &file.tensors[0], 16).unwrap();
        let vals: Vec<String> = p.values.unwrap().iter().map(|v| v.to_string()).collect();
        assert_eq!(vals, ["1.250000", "-3.500000"]);
        assert_eq!(p.elements_available, 2);
    }

    #[test]
    fn validate_rejects_data_past_eof_and_misalignment() {
        let f = parse(one_f32_tensor(0, 1000, None, &[1.0])).unwrap();
        assert!(validate_layout(&f)
            .unwrap_err()
            .to_string()
            .contains("extends past end of file"));

        let f = parse(one_f32_tensor(4, 1, None, &[1.0])).unwrap();
        assert!(validate_layout(&f)
            .unwrap_err()
            .to_string()
            .contains("not a multiple of the alignment"));
    }

    #[test]
    fn validate_rejects_overlapping_tensors() {
        let mut b = header(3, 2, 0);
        tensor_info(&mut b, "a", &[16], 0, 0);
        tensor_info(&mut b, "b", &[16], 0, 32);
        pad_to(&mut b, 32);
        b.extend_from_slice(&[0u8; 128]);
        let f = parse(b).unwrap();
        assert!(validate_layout(&f)
            .unwrap_err()
            .to_string()
            .contains("overlaps"));
    }

    #[test]
    fn preview_of_truncated_tensor_stops_at_eof() {
        let bytes = one_f32_tensor(0, 100, None, &[2.0, 4.0, 8.0]);
        let (file, mut cur) = parse_gguf(Cursor::new(bytes)).unwrap();
        let p = read_tensor_preview(&file, &mut cur, &file.tensors[0], 16).unwrap();
        assert_eq!(p.values.unwrap().len(), 3);
        assert_eq!(p.elements_available, 3);
    }

    #[test]
    fn f16_conversion_matches_ieee_reference_points() {
        assert_eq!(f16_to_f32(0x3C00), 1.0);
        assert_eq!(f16_to_f32(0xC000), -2.0);
        assert_eq!(f16_to_f32(0x7BFF), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x03FF), 1023.0 * 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
    }

    #[test]
    fn checksum_is_deterministic_and_order_sensitive() {
        let a = vec![
            ("x".to_string(), "1".to_string()),
            ("y".to_string(), "2".to_string()),
        ];
        let b = vec![
            ("y".to_string(), "2".to_string()),
            ("x".to_string(), "1".to_string()),
        ];
        assert_eq!(ternary_checksum(&a), ternary_checksum(&a.clone()));
        assert_ne!(ternary_checksum(&a), ternary_checksum(&b));
    }

    /*-----------------------------------------------------------------
      Differential against llama.cpp's reference writer/quantizer
      (tests/fixtures/make_tiny_gguf.py; expected values printed by gguf-py)
    -----------------------------------------------------------------*/

    const TINY: &[u8] = include_bytes!("tests/fixtures/tiny.gguf");

    fn tiny() -> (GgufFile, Cursor<&'static [u8]>) {
        parse_gguf(Cursor::new(TINY)).expect("reference fixture must parse")
    }

    fn preview_f32(name: &str, head: usize) -> Vec<f32> {
        let (file, mut cur) = tiny();
        let t = file.tensors.iter().find(|t| t.name == name).unwrap();
        let p = read_tensor_preview(&file, &mut cur, t, head).unwrap();
        p.values
            .unwrap()
            .into_iter()
            .map(|v| match v {
                GgufValue::Float32(x) => x,
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn reference_fixture_metadata_and_layout() {
        let (file, _) = tiny();
        validate_layout(&file).unwrap();
        let meta = file.metadata_strings();
        assert_eq!(lookup(&meta, "general.architecture"), Some("llama"));
        assert_eq!(lookup(&meta, "general.name"), Some("tiny-test"));
        assert_eq!(lookup(&meta, "general.flag"), Some("true"));
        assert_eq!(lookup(&meta, "llama.block_count"), Some("2"));
        assert_eq!(lookup(&meta, "test.neg"), Some("-5"));
        assert_eq!(lookup(&meta, "test.pi"), Some("3.250000"));
        assert_eq!(
            lookup(&meta, "tokenizer.ggml.tokens"),
            Some("[<s>, </s>, hi]")
        );
        // Pinned: the checksum folds metadata in file order, so it is stable per file.
        assert_eq!(
            ternary_checksum(&meta),
            "1222201022002020012212120112222012210001"
        );
        let layout: Vec<(&str, u32, u64)> = file
            .tensors
            .iter()
            .map(|t| (t.name.as_str(), t.kind, file.data_start + t.offset))
            .collect();
        // Absolute data offsets as reported by gguf-py GGUFReader.
        assert_eq!(
            layout,
            [
                ("f32.weight", 0, 512),
                ("f16.weight", 1, 544),
                ("q8.weight", 8, 576),
                ("q4.weight", 2, 640)
            ]
        );
    }

    #[test]
    // Literals are the exact f32 values printed by gguf-py, kept verbatim for traceability.
    #[allow(clippy::excessive_precision)]
    fn reference_fixture_dequantizes_like_gguf_py() {
        assert_eq!(preview_f32("f32.weight", 16), [1.5, -2.0, 3.25, 0.0]);
        let f16 = preview_f32("f16.weight", 16);
        assert_eq!(&f16[..3], [1.0, -0.5, 65504.0]);
        assert_eq!(f16[3], f16_to_f32(0x0001)); // 6e-8 rounds to the smallest subnormal
        assert_eq!(
            preview_f32("q8.weight", 8),
            [
                -3.999755859375,
                -3.747802734375,
                -3.495849609375,
                -3.243896484375,
                -2.991943359375,
                -2.739990234375,
                -2.488037109375,
                -2.236083984375
            ]
        );
        assert_eq!(
            preview_f32("q4.weight", 8),
            [-4.0, -3.5, -3.5, -3.0, -3.0, -2.5, -2.5, -2.0]
        );
    }
}
