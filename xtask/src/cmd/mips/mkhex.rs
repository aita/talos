//! ELF32 little-endian -> imem / dmem $readmemh images (one 32-bit word per
//! line, little-endian words). Allocated PROGBITS sections below DMEM_BASE
//! go to imem (address 0), the rest to dmem (relative to DMEM_BASE).

const DMEM_BASE: u32 = 0x1000_0000;
const SHF_ALLOC: u32 = 2;
const SHT_NOBITS: u32 = 8;

fn u16_at(b: &[u8], o: usize) -> Result<u16, String> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "truncated ELF".into())
}

fn u32_at(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| "truncated ELF".into())
}

/// (address, contents) of the allocated sections with contents
fn sections(elf: &[u8]) -> Result<Vec<(u32, &[u8])>, String> {
    if elf.len() < 6 || &elf[..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 1 {
        return Err("need ELF32 little-endian".into());
    }
    let shoff = u32_at(elf, 0x20)? as usize;
    let shentsize = u16_at(elf, 0x2E)? as usize;
    let shnum = u16_at(elf, 0x30)? as usize;
    let mut v = Vec::new();
    for i in 0..shnum {
        let h = shoff + i * shentsize;
        let (typ, flags, addr, off, size) =
            (u32_at(elf, h + 4)?, u32_at(elf, h + 8)?, u32_at(elf, h + 12)?, u32_at(elf, h + 16)?, u32_at(elf, h + 20)?);
        if flags & SHF_ALLOC != 0 && typ != SHT_NOBITS && size != 0 {
            let (off, size) = (off as usize, size as usize);
            let end = (off + size).min(elf.len());
            v.push((addr, elf.get(off.min(end)..end).unwrap_or(&[])));
        }
    }
    Ok(v)
}

fn write(path: &str, image: &[u8]) -> Result<usize, String> {
    let mut image = image.to_vec();
    image.resize(image.len().div_ceil(4) * 4, 0);
    let mut words: Vec<u32> = image.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if words.is_empty() {
        words.push(0);
    }
    let text: String = words.iter().map(|w| format!("{w:08x}\n")).collect();
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    Ok(words.len())
}

pub fn main(args: &[String]) -> Result<i32, String> {
    let [elf_path, imem_path, dmem_path] = args else {
        return Err("usage: cargo xtask mips mkhex PROG.elf IMEM.hex DMEM.hex".into());
    };
    let elf = std::fs::read(elf_path).map_err(|e| format!("{elf_path}: {e}"))?;
    let (mut imem, mut dmem) = (Vec::new(), Vec::new());
    for (addr, data) in sections(&elf).map_err(|e| format!("{elf_path}: {e}"))? {
        let (mem, base) = if addr < DMEM_BASE { (&mut imem, 0) } else { (&mut dmem, DMEM_BASE) };
        let a = (addr - base) as usize;
        if mem.len() < a + data.len() {
            mem.resize(a + data.len(), 0u8);
        }
        mem[a..a + data.len()].copy_from_slice(data);
    }
    let (ni, nd) = (write(imem_path, &imem)?, write(dmem_path, &dmem)?);
    eprintln!("{elf_path}: imem {ni} words, dmem {nd} words");
    Ok(0)
}
