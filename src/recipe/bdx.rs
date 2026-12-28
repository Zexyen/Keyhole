//! `bdscript`: assembles the text form of the game's AI scripts.
use super::table::number;
use super::{Res, scalar};
use std::collections::HashMap;
use yaml_rust2::Yaml;

#[derive(Clone, Copy, PartialEq)]
enum Args {
    Bare,
    /// 32-bit integer or address.
    Int,
    Float,
    /// 16-bit offset.
    Off,
    /// 16-bit distance to a label.
    Jump,
    /// Stack size, then a 16-bit distance.
    Call,
    /// Stack size, then a 32-bit distance.
    FarCall,
    /// Size, then a 16-bit offset.
    Copy,
    /// Size only.
    Size,
    /// Function table, then function number.
    Sys,
}
use Args::*;

impl Args {
    fn words(self) -> usize {
        match self {
            Bare | Size => 1,
            Off | Jump | Call | Sys => 2,
            Int | Float | FarCall | Copy => 3,
        }
    }
}

/// Name, then the three numbers packed into the opcode as `a | b << 4 | c << 6`.
const OPS: &[(&str, u16, u16, u16, Args)] = &[
    ("pushImm", 0, 0, 0, Int),
    ("pushImmf", 0, 1, 0, Float),
    ("pushFromPSp", 0, 2, 0, Off),
    ("pushFromPWp", 0, 2, 1, Off),
    ("pushFromPSpVal", 0, 2, 2, Off),
    ("pushFromPAi", 0, 2, 3, Off),
    ("pushFromFSp", 0, 3, 0, Off),
    ("pushFromFWp", 0, 3, 1, Off),
    ("pushFromFSpVal", 0, 3, 2, Off),
    ("pushFromFAi", 0, 3, 3, Off),
    ("popToSp", 1, 0, 0, Off),
    ("popToWp", 1, 0, 1, Off),
    ("popToSpVal", 1, 0, 2, Off),
    ("popToAi", 1, 0, 3, Off),
    ("memcpyToSp", 2, 0, 0, Copy),
    ("memcpyToWp", 2, 0, 1, Copy),
    ("memcpyToSpVal", 2, 0, 2, Copy),
    ("memcpyToSpAi", 2, 0, 3, Copy),
    ("fetchValue", 3, 0, 0, Off),
    ("memcpy", 4, 0, 0, Size),
    ("citf", 5, 0, 0, Bare),
    ("neg", 5, 0, 2, Bare),
    ("inv", 5, 0, 3, Bare),
    ("eqz", 5, 0, 4, Bare),
    ("abs", 5, 0, 5, Bare),
    ("msb", 5, 0, 6, Bare),
    ("info", 5, 0, 7, Bare),
    ("neqz", 5, 0, 9, Bare),
    ("msbi", 5, 0, 10, Bare),
    ("ipos", 5, 0, 11, Bare),
    ("cfti", 5, 1, 1, Bare),
    ("negf", 5, 1, 2, Bare),
    ("absf", 5, 1, 5, Bare),
    ("infzf", 5, 1, 6, Bare),
    ("infoezf", 5, 1, 7, Bare),
    ("eqzf", 5, 1, 8, Bare),
    ("neqzf", 5, 1, 9, Bare),
    ("supoezf", 5, 1, 10, Bare),
    ("supzf", 5, 1, 11, Bare),
    ("add", 6, 0, 0, Bare),
    ("sub", 6, 0, 1, Bare),
    ("mul", 6, 0, 2, Bare),
    ("div", 6, 0, 3, Bare),
    ("mod", 6, 0, 4, Bare),
    ("and", 6, 0, 5, Bare),
    ("or", 6, 0, 6, Bare),
    ("xor", 6, 0, 7, Bare),
    ("sll", 6, 0, 8, Bare),
    ("sra", 6, 0, 9, Bare),
    ("eqzv", 6, 0, 10, Bare),
    ("neqzv", 6, 0, 11, Bare),
    ("addf", 6, 1, 0, Bare),
    ("subf", 6, 1, 1, Bare),
    ("mulf", 6, 1, 2, Bare),
    ("divf", 6, 1, 3, Bare),
    ("modf", 6, 1, 4, Bare),
    ("jmp", 7, 0, 0, Jump),
    ("jz", 7, 0, 1, Jump),
    ("jnz", 7, 0, 2, Jump),
    ("gosub", 8, 0, 0, Call),
    ("halt", 9, 0, 0, Bare),
    ("exit", 9, 0, 1, Bare),
    ("ret", 9, 0, 2, Bare),
    ("drop", 9, 0, 3, Bare),
    ("dup", 9, 0, 5, Bare),
    ("sin", 9, 0, 6, Bare),
    ("cos", 9, 0, 7, Bare),
    ("degr", 9, 0, 8, Bare),
    ("radd", 9, 0, 9, Bare),
    ("syscall", 10, 0, 0, Sys),
    ("gosub32", 11, 0, 0, FarCall),
];

/// Splits on commas outside quotes and drops the `;` comment.
fn split(s: &str) -> Vec<&str> {
    let (mut out, mut quote, mut from) = (Vec::new(), None, 0);
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => (),
            (_, '\'' | '"') => quote = Some(c),
            (_, ',') => {
                out.push(s[from..i].trim());
                from = i + 1;
            }
            (_, ';') => {
                end = i;
                break;
            }
            _ => (),
        }
    }
    out.push(s[from..end].trim());
    out.retain(|a| !a.is_empty());
    out
}

/// Bytes a `db`, `dw` or `dd` line holds.
fn data(size: usize, args: &[&str], labels: Option<&HashMap<&str, i64>>) -> Res<Vec<u8>> {
    let mut out = Vec::new();
    for a in args {
        if let Some(q) = a.strip_prefix(['\'', '"']) {
            let q = &q[..q.len().saturating_sub(1)];
            out.extend(q.as_bytes());
            continue;
        }
        let n = match (labels, a.contains('.').then(|| a.parse::<f32>().ok()).flatten()) {
            (_, Some(f)) if size == 4 => f.to_bits() as i64,
            (Some(l), _) => value(a, l)?,
            _ => 0,
        };
        out.extend(&n.to_le_bytes()[..size]);
    }
    Ok(out)
}

fn value(a: &str, labels: &HashMap<&str, i64>) -> Res<i64> {
    let n = labels.get(a).copied().or_else(|| number(&Yaml::String(a.into())).filter(|n| n.fract() == 0.0).map(|n| n as i64));
    n.ok_or_else(|| format!("unknown label or number {a}"))
}

fn short(n: i64) -> Res<[u8; 2]> {
    if (-0x8000..0x10000).contains(&n) { Ok((n as u16).to_le_bytes()) } else { Err(format!("{n} is out of range")) }
}

fn data_size(op: &str) -> Option<usize> {
    [("db", 1), ("dw", 2), ("dd", 4)].iter().find(|d| d.0 == op).map(|d| d.1)
}

pub fn compile(source: &str) -> Res<Vec<u8>> {
    let mut lines = source.lines().enumerate();
    let mut header = String::new();
    lines.by_ref().find(|(_, l)| l.trim_end() == "---").ok_or("the header is missing")?;
    loop {
        match lines.next().ok_or("the header never ends")?.1 {
            l if l.trim_end() == "---" => break,
            l => header += &format!("{l}\n"),
        }
    }
    let header = super::yaml::load(&header)?;
    let triggers = header["Triggers"].as_vec().map_or(&[][..], |t| t);

    // First pass: where every label ends up. Code addresses count words from byte 16, work memory counts bytes.
    let start = 12 + (triggers.len() + 1) * 8;
    let (mut code, mut work, mut in_work) = (start, 0, false);
    let mut labels = HashMap::new();
    let mut body = Vec::new();
    for (n, line) in lines {
        let at = |e: String| format!("line {}: {e}", n + 1);
        let mut line = line.trim();
        if let Some((name, rest)) = line.split_once(':')
            && !name.is_empty()
            && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            code = if in_work { code } else { code.next_multiple_of(2) };
            let address = if in_work { work } else { code / 2 };
            if labels.insert(name, address as i64).is_some() {
                return Err(at(format!("label {name} is used twice")));
            }
            line = rest.trim();
        }
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let args = split(rest);
        if op.is_empty() || op.starts_with(';') {
            continue;
        }
        if op == "section" {
            in_work = args.first() == Some(&".bss");
            continue;
        }
        if let Some(size) = [("resb", 1), ("resw", 2), ("resd", 4)].iter().find(|r| r.0 == op).map(|r| r.1) {
            let count = args.first().and_then(|a| a.parse::<usize>().ok()).ok_or_else(|| at(format!("bad size {rest}")))?;
            work += size * count;
            continue;
        }
        let size = match data_size(op) {
            Some(size) => data(size, &args, None).map_err(at)?.len(),
            None => {
                code = code.next_multiple_of(2);
                let op = OPS.iter().find(|o| o.0 == op).ok_or_else(|| at(format!("unknown instruction {op}")))?;
                op.4.words() * 2
            }
        };
        body.push((n, op, args, code));
        code += size;
    }

    let mut out = scalar(&header["Name"]).unwrap_or_default().into_bytes();
    out.truncate(15);
    out.resize(16, 0);
    for key in ["WorkSize", "StackSize", "TempSize"] {
        let size = number(&header[key]).ok_or(format!("{key} is missing"))? as i32;
        // Edited scripts often reserve more than their header says.
        let least = if key == "WorkSize" { work as i32 } else { 0 };
        out.extend(size.max(least).to_le_bytes());
    }
    for t in triggers {
        let entry = value(&scalar(&t["Addr"]).unwrap_or_default(), &labels)?;
        out.extend((number(&t["Key"]).ok_or("a trigger has no Key")? as i32).to_le_bytes());
        out.extend((entry as i32).to_le_bytes());
    }
    out.extend([0; 8]);
    for (n, op, args, code) in body {
        out.resize(16 + code, 0);
        let bytes = match data_size(op) {
            Some(size) => data(size, &args, Some(&labels)),
            None => instruction(op, &args, code / 2, &labels),
        };
        out.extend(bytes.map_err(|e| format!("line {}: {e}", n + 1))?);
    }
    out.resize(out.len().next_multiple_of(2), 0);
    Ok(out)
}

fn instruction(name: &str, args: &[&str], at: usize, labels: &HashMap<&str, i64>) -> Res<Vec<u8>> {
    let (_, a, b, c, kind) = *OPS.iter().find(|o| o.0 == name).unwrap();
    let want = match kind {
        Bare => 0,
        Int | Float | Off | Jump | Size => 1,
        Call | FarCall | Copy | Sys => 2,
    };
    if args.len() != want {
        return Err(format!("{name} takes {want} values"));
    }
    let arg = |i: usize| value(args[i], labels);
    let small = |i: usize| arg(i).and_then(|v| if (0..1024).contains(&v) { Ok(v as u16) } else { Err(format!("{v} is out of range")) });
    let away = |i: usize| arg(i).map(|v| v - (at + kind.words()) as i64);
    let distance = |i: usize| {
        away(i).and_then(|v| i16::try_from(v).map_err(|_| format!("{} is too far away", args[i]))).map(i16::to_le_bytes)
    };
    let (c, rest): (u16, Vec<u8>) = match kind {
        Bare => (c, vec![]),
        Int => (c, (arg(0)? as i32).to_le_bytes().into()),
        Float => {
            let f = number(&Yaml::String(args[0].into())).ok_or_else(|| format!("{} is not a number", args[0]))?;
            (c, (f as f32).to_le_bytes().into())
        }
        Off => (c, short(arg(0)?)?.into()),
        Jump => (c, distance(0)?.into()),
        Call => (small(0)?, distance(1)?.into()),
        FarCall => (small(0)?, (away(1)? as i32).to_le_bytes().into()),
        Copy => (c, [short(arg(0)?)?, short(arg(1)?)?].concat()),
        Size => (small(0)?, vec![]),
        Sys => (small(0)?, short(arg(1)?)?.into()),
    };
    Ok([(a | b << 4 | c << 6).to_le_bytes().to_vec(), rest].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_jumps_data_and_work_memory() {
        let source = "---\nWorkSize: 0\nStackSize: 512\nTempSize: 512\nTriggers:\n- Key: 9\n  Addr: MAIN\nName: test\n\n---\n \
             section .text\nMAIN:\n pushFromPAi TXT ; \"note\"\n popToWp W0\n jz END\n syscall 1, 147 ; trap\n\
             END:\n ret\nTXT:\n db 'a;b',0\n section .bss\nW0:\n resb 4\nW4:\n";
        let b = compile(source).unwrap();
        assert_eq!((&b[..5], b[16]), (&b"test\0"[..], 4));
        let words: Vec<u16> = b[28..].chunks(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
        // Key 9 enters at word 14, right after the empty closing trigger.
        assert_eq!(words[..8], [9, 0, 14, 0, 0, 0, 0, 0]);
        assert_eq!(words[8..], [0xe0, 23, 0x41, 0, 0x47, 2, 0x4a, 147, 0x89, 0x3b61, 0x62]);
        assert!(compile(&source.replace("jz END", "jz NOWHERE")).is_err());
    }
}
