//! Waveform dumping: the VCD system tasks of IEEE 1800-2017 §21.7
//! ($dumpfile, $dumpvars with levels and scopes, $dumpoff, $dumpon, $dumpall,
//! $dumplimit, $dumpflush) writing either a VCD file or, for a `.fst` file name
//! or with `--fst`, an FST file (the GTKWave format, written with the
//! fst-writer crate).
//!
//! This is a child module of the kernel so that it can use the kernel state.

use super::*;
use fst_writer::{FstBodyWriter, FstFileType, FstHeaderWriter, FstInfo, FstScopeType, FstSignalId, FstSignalType, FstVarDirection, FstVarType};

type FstOut = FstBodyWriter<std::io::BufWriter<std::fs::File>>;

enum Sink {
    Vcd(std::io::BufWriter<std::fs::File>),
    Fst(Option<FstOut>),
}

/// one dumped variable (aliases share it)
struct Sig {
    var: VarId,
    id: String,
    fst: Option<FstSignalId>,
}

pub(super) struct Wave {
    sink: Sink,
    sigs: Vec<Sig>,
    by_var: HashMap<VarId, usize>,
    last_time: Option<u64>,
    on: bool,
    /// $dumplimit: maximum file size in bytes
    limit: Option<u64>,
    bytes: u64,
    /// the size limit was reached: nothing more is written
    stopped: bool,
}

/// variables selected by $dumpvars calls whose dump has not started yet
#[derive(Default)]
pub(super) struct DumpSel {
    /// variables named explicitly
    vars: Vec<VarId>,
    /// names of variables (--wave-scope)
    names: Vec<String>,
    /// scopes (None: all top-level scopes) and levels (0: all levels below)
    scopes: Vec<(Option<String>, usize)>,
}

impl DumpSel {
    /// is the hierarchical name selected
    fn has(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name) || self.scopes.iter().any(|(s, levels)| {
            let depth = match s {
                None => Some(name.split('.').count() - 1),
                Some(s) => name.strip_prefix(s.as_str()).and_then(|r| r.strip_prefix('.')).map(|r| r.split('.').count()),
            };
            depth.map_or(false, |k| *levels == 0 || k <= *levels)
        })
    }
}

/// can the variable be dumped
fn dumpable(v: &Var) -> bool {
    !v.name.contains('$') && !v.is_array() && matches!(v.kind, VKind::Logic | VKind::Real)
}

/// the value as VCD bits, most significant first
fn bits_of(var: &Var, x: &V) -> String {
    let mut s = String::with_capacity(var.w as usize);
    for i in (0..var.w).rev() {
        s.push(match x.bit(i) {
            (false, false) => '0',
            (true, false) => '1',
            (true, true) => 'x',
            (false, true) => 'z',
        });
    }
    s
}

/// VCD vector compression: leading bits equal to the left-extension value are dropped
fn compress(s: &str) -> &str {
    let b = s.as_bytes();
    let c = b[0];
    if c == b'1' {
        return s;
    }
    let mut i = 0;
    while i + 1 < b.len() && b[i + 1] == c {
        i += 1;
    }
    // "0001" -> "1" (0 extends a leading 1), but "000x" -> "0x"
    if c == b'0' && i + 1 < b.len() && b[i + 1] == b'1' {
        i += 1;
    }
    &s[i..]
}

fn real_str(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else {
        format!("{}", f)
    }
}

impl Wave {
    fn write_vcd(&mut self, s: &str) {
        if self.stopped {
            return;
        }
        if let Sink::Vcd(o) = &mut self.sink {
            let _ = o.write_all(s.as_bytes());
            self.bytes += s.len() as u64;
            if let Some(l) = self.limit {
                if self.bytes >= l {
                    let _ = o.write_all(b"$comment Dump limit reached $end\n");
                    self.stopped = true;
                }
            }
        }
    }

    fn time(&mut self, t: u64) {
        if self.last_time != Some(t) {
            self.last_time = Some(t);
            match &mut self.sink {
                Sink::Vcd(_) => self.write_vcd(&format!("#{}\n", t)),
                Sink::Fst(Some(f)) => {
                    let _ = f.time_change(t);
                }
                Sink::Fst(None) => {}
            }
        }
    }

    /// write the value of signal k (`x` = None: all x)
    fn value(&mut self, k: usize, var: &Var, x: Option<&V>) {
        let real = var.kind == VKind::Real;
        match &mut self.sink {
            Sink::Vcd(_) => {
                let id = &self.sigs[k].id;
                let line = if real {
                    format!("r{} {}\n", real_str(x.map_or(f64::NAN, |x| f64::from_bits(x.lo()))), id)
                } else {
                    let s = match x {
                        Some(x) => bits_of(var, x),
                        None => "x".repeat(var.w as usize),
                    };
                    if var.w == 1 {
                        format!("{}{}\n", s, id)
                    } else {
                        format!("b{} {}\n", compress(&s), id)
                    }
                };
                self.write_vcd(&line);
            }
            Sink::Fst(Some(f)) => {
                if let Some(id) = self.sigs[k].fst {
                    if real {
                        let v = x.map_or(f64::NAN, |x| f64::from_bits(x.lo()));
                        let _ = f.signal_change(id, &v.to_le_bytes());
                    } else {
                        let s = match x {
                            Some(x) => bits_of(var, x),
                            None => "x".repeat(var.w as usize),
                        };
                        let _ = f.signal_change(id, s.as_bytes());
                    }
                }
            }
            Sink::Fst(None) => {}
        }
    }

    fn flush(&mut self) {
        match &mut self.sink {
            Sink::Vcd(o) => {
                let _ = o.flush();
            }
            Sink::Fst(_) => {}
        }
    }

    fn close(&mut self, t: u64) {
        match &mut self.sink {
            Sink::Vcd(_) => {
                if self.last_time != Some(t) {
                    self.write_vcd(&format!("#{}\n", t));
                }
                self.flush();
            }
            Sink::Fst(f) => {
                if let Some(mut f) = f.take() {
                    let _ = f.time_change(t);
                    let _ = f.finish();
                }
            }
        }
    }
}

impl Kernel {
    /// --wave FILE: dump from the start; `names`: scopes or variables (none:
    /// all), `levels` as in $dumpvars
    pub fn dump_all(&mut self, file: &str, names: &[String], levels: usize) -> Result<(), String> {
        let d = self.d.clone();
        let dumped = || d.vars.iter().filter(|v| dumpable(v)).map(|v| v.name.as_str()).chain(d.aliases.iter().filter(|(_, v)| dumpable(&d.vars[*v as usize])).map(|(n, _)| n.as_str()));
        let mut sel = DumpSel::default();
        if names.is_empty() {
            sel.scopes.push((None, levels));
        }
        for n in names {
            if d.scopes.iter().any(|(p, _)| p == n) {
                sel.scopes.push((Some(n.clone()), levels));
            } else if dumped().any(|x| x == n) {
                sel.names.push(n.clone());
            } else if d.vars.iter().any(|v| v.name == *n) {
                return Err(format!("--wave-scope: {} cannot be dumped (an array or a dynamic variable)", n));
            } else {
                let hint = crate::cli::suggest(n, d.scopes.iter().map(|(p, _)| p.as_str()).chain(dumped()));
                return Err(format!("--wave-scope: no scope or variable {}{}", n, hint.map_or(String::new(), |h| format!(" (did you mean {}?)", h))));
            }
        }
        // a file that cannot be written ends the run before it starts
        std::fs::File::create(file).map_err(|e| format!("--wave: {}: {}", file, e))?;
        self.vcd_path = file.to_string();
        self.dump_cli = Some(false);
        self.dump_select(sel);
        Ok(())
    }

    /// a $dump... task of the design under --wave
    pub(super) fn dump_ignored(&mut self, name: &str) {
        if self.dump_cli == Some(false) {
            self.dump_cli = Some(true);
            eprintln!("note: --wave: {} and the other $dump... calls of the design are ignored", name);
        }
    }

    /// $dumpvars(levels, scope_or_var, ...): selects variables; the dump starts
    /// at the end of the current time step
    pub(super) fn dumpvars(&mut self, args: &[SysArg]) -> Result<(), String> {
        if self.vcd.is_some() {
            // the dump has started: later $dumpvars calls are ignored (as in iverilog)
            return Ok(());
        }
        let levels = match args.first() {
            Some(SysArg::E(e)) => {
                let mut ev = Ev::new(self);
                let v = ev.eval(e)?;
                v.to_u64().unwrap_or(0) as usize
            }
            _ => 0,
        };
        let mut sel = self.dump_sel.take().unwrap_or_default();
        for a in args.iter().skip(1) {
            match a {
                SysArg::Scope(s) => sel.scopes.push((Some(s.clone()), levels)),
                SysArg::E(e) => {
                    if let EK::Var(v) = e.k {
                        sel.vars.push(v)
                    }
                }
                SysArg::Arr(v) => sel.vars.push(*v),
                _ => {}
            }
        }
        if args.len() <= 1 {
            sel.scopes.push((None, levels));
        }
        self.dump_select(sel);
        Ok(())
    }

    fn dump_select(&mut self, sel: DumpSel) {
        self.dump_sel = Some(sel);
        // compiled code must report changes from now on
        for f in self.jit_flags.iter_mut() {
            *f |= 1;
        }
    }

    /// start the dump selected by $dumpvars: header and initial values
    fn dump_start(&mut self) -> Result<(), String> {
        let sel = match self.dump_sel.take() {
            Some(s) => s,
            None => return Ok(()),
        };
        let d = self.d.clone();
        // dumped names: the variables and the aliases (ports bound to another variable)
        let mut items: Vec<(Vec<String>, VarId)> = Vec::new();
        for (i, v) in d.vars.iter().enumerate() {
            if dumpable(v) && (sel.vars.contains(&(i as VarId)) || sel.has(&v.name)) {
                items.push((v.name.split('.').map(|s| s.to_string()).collect(), i as VarId));
            }
        }
        for (name, v) in &d.aliases {
            if dumpable(&d.vars[*v as usize]) && sel.has(name) {
                let p: Vec<String> = name.split('.').map(|s| s.to_string()).collect();
                if !items.iter().any(|(q, _)| *q == p) {
                    items.push((p, *v));
                }
            }
        }
        items.sort();
        let fst = self.dump_fst || self.vcd_path.ends_with(".fst");
        let mut w = Wave { sink: Sink::Fst(None), sigs: Vec::new(), by_var: HashMap::new(), last_time: None, on: true, limit: self.dump_limit, bytes: 0, stopped: false };
        let kind_of = |var: &Var| -> &'static str {
            if var.kind == VKind::Real {
                "real"
            } else if var.is_net {
                "wire"
            } else if var.w == 32 && var.signed && !var.two_state {
                "integer"
            } else {
                "reg"
            }
        };
        if fst {
            let info = FstInfo {
                start_time: 0,
                timescale_exponent: self.d.precision as i8,
                version: format!("Talos {}", env!("CARGO_PKG_VERSION")),
                date: "today".into(),
                file_type: FstFileType::Verilog,
            };
            let mut h = FstHeaderWriter::open(&self.vcd_path, &info).map_err(|e| format!("{}: {}", self.vcd_path, e))?;
            let mut cur: Vec<String> = Vec::new();
            for (path, v) in &items {
                let scope = &path[..path.len() - 1];
                let mut common = 0;
                while common < cur.len() && common < scope.len() && cur[common] == scope[common] {
                    common += 1;
                }
                for _ in common..cur.len() {
                    let _ = h.up_scope();
                }
                for s in &scope[common..] {
                    let _ = h.scope(s, s, FstScopeType::Module);
                }
                cur = scope.to_vec();
                let var = &d.vars[*v as usize];
                let (st, vt) = if var.kind == VKind::Real {
                    (FstSignalType::real(), FstVarType::Real)
                } else {
                    let vt = match kind_of(var) {
                        "wire" => FstVarType::Wire,
                        "integer" => FstVarType::Integer,
                        _ => FstVarType::Reg,
                    };
                    (FstSignalType::bit_vec(var.w.max(1)), vt)
                };
                let name = if var.w > 1 && var.kind != VKind::Real { format!("{} [{}:0]", path.last().unwrap(), var.w - 1) } else { path.last().unwrap().clone() };
                let alias = w.by_var.get(v).and_then(|k| w.sigs[*k].fst);
                let id = h.var(&name, st, vt, FstVarDirection::Implicit, alias).map_err(|e| format!("{}: {}", self.vcd_path, e))?;
                if alias.is_none() {
                    w.by_var.insert(*v, w.sigs.len());
                    w.sigs.push(Sig { var: *v, id: String::new(), fst: Some(id) });
                }
            }
            for _ in 0..cur.len() {
                let _ = h.up_scope();
            }
            let b = h.finish().map_err(|e| format!("{}: {}", self.vcd_path, e))?;
            w.sink = Sink::Fst(Some(b));
        } else {
            let f = std::fs::File::create(&self.vcd_path).map_err(|e| format!("{}: {}", self.vcd_path, e))?;
            w.sink = Sink::Vcd(std::io::BufWriter::new(f));
            let mut hdr = format!("$date\n\ttoday\n$end\n$version\n\tTalos {}\n$end\n$timescale\n\t{}\n$end\n", env!("CARGO_PKG_VERSION"), unit_str(self.d.precision));
            let mut cur: Vec<String> = Vec::new();
            for (path, v) in &items {
                let scope = &path[..path.len() - 1];
                let mut common = 0;
                while common < cur.len() && common < scope.len() && cur[common] == scope[common] {
                    common += 1;
                }
                for _ in common..cur.len() {
                    hdr.push_str("$upscope $end\n");
                }
                for s in &scope[common..] {
                    hdr.push_str(&format!("$scope module {} $end\n", s));
                }
                cur = scope.to_vec();
                let k = match w.by_var.get(v) {
                    Some(k) => *k,
                    None => {
                        let k = w.sigs.len();
                        w.by_var.insert(*v, k);
                        w.sigs.push(Sig { var: *v, id: vcd_id(k), fst: None });
                        k
                    }
                };
                let var = &d.vars[*v as usize];
                let range = if var.w > 1 && var.kind != VKind::Real { format!(" [{}:0]", var.w - 1) } else { String::new() };
                let size = if var.kind == VKind::Real { 1 } else { var.w };
                hdr.push_str(&format!("$var {} {} {} {}{} $end\n", kind_of(var), size, w.sigs[k].id, path.last().unwrap(), range));
            }
            for _ in 0..cur.len() {
                hdr.push_str("$upscope $end\n");
            }
            hdr.push_str("$enddefinitions $end\n");
            w.write_vcd(&hdr);
        }
        w.time(self.time);
        w.write_vcd("$dumpvars\n");
        self.dump_values(&mut w, false);
        w.write_vcd("$end\n");
        // changes before this point are part of the initial values
        for v in std::mem::take(&mut self.dirty) {
            self.dirty_mark[v as usize] = false;
        }
        self.vcd = Some(w);
        Ok(())
    }

    /// the current values of all dumped signals (or x for all)
    fn dump_values(&mut self, w: &mut Wave, xs: bool) {
        for k in 0..w.sigs.len() {
            let v = w.sigs[k].var;
            let x = if xs { None } else { Some(self.get(v, 0)) };
            let d = self.d.clone();
            w.value(k, &d.vars[v as usize], x.as_ref());
        }
    }

    /// $dumpoff / $dumpon / $dumpall / $dumplimit / $dumpflush
    pub(super) fn dump_control(&mut self, name: &str, args: &[SysArg]) -> Result<(), String> {
        if name == "$dumplimit" {
            if let Some(SysArg::E(e)) = args.first() {
                let mut ev = Ev::new(self);
                let v = ev.eval(e)?;
                self.dump_limit = Some(v.lo());
                if let Some(w) = &mut self.vcd {
                    w.limit = self.dump_limit;
                }
            }
            return Ok(());
        }
        if self.dump_sel.is_some() {
            self.dump_start()?;
        }
        let mut w = match self.vcd.take() {
            Some(w) => w,
            None => return Ok(()),
        };
        match name {
            "$dumpoff" if w.on => {
                // pending changes of this time step are dumped first
                self.vcd = Some(w);
                self.vcd_dump();
                w = self.vcd.take().unwrap();
                w.time(self.time);
                w.write_vcd("$dumpoff\n");
                self.dump_values(&mut w, true);
                w.write_vcd("$end\n");
                w.on = false;
            }
            "$dumpon" if !w.on => {
                w.on = true;
                w.time(self.time);
                w.write_vcd("$dumpon\n");
                self.dump_values(&mut w, false);
                w.write_vcd("$end\n");
                for v in std::mem::take(&mut self.dirty) {
                    self.dirty_mark[v as usize] = false;
                }
            }
            "$dumpall" if w.on => {
                w.time(self.time);
                w.write_vcd("$dumpall\n");
                self.dump_values(&mut w, false);
                w.write_vcd("$end\n");
                for v in std::mem::take(&mut self.dirty) {
                    self.dirty_mark[v as usize] = false;
                }
            }
            "$dumpflush" => w.flush(),
            _ => {}
        }
        self.vcd = Some(w);
        Ok(())
    }

    /// postponed region: dump the variables that changed in this time step
    pub(super) fn vcd_dump(&mut self) {
        if self.dump_sel.is_some() {
            if let Err(e) = self.dump_start() {
                self.warn(&e);
                self.dump_sel = None;
            }
            return;
        }
        let dirty = std::mem::take(&mut self.dirty);
        for v in &dirty {
            self.dirty_mark[*v as usize] = false;
        }
        let mut w = match self.vcd.take() {
            Some(w) => w,
            None => return,
        };
        if w.on && !w.stopped {
            let d = self.d.clone();
            for v in dirty {
                if let Some(k) = w.by_var.get(&v).copied() {
                    w.time(self.time);
                    let x = self.get(v, 0);
                    w.value(k, &d.vars[v as usize], Some(&x));
                }
            }
        }
        self.vcd = Some(w);
    }

    /// end of simulation: final time stamp, close the file
    pub fn finish_dump(&mut self) {
        // (after a run-time error: the changes of the last time step)
        self.vcd_dump();
        if let Some(mut w) = self.vcd.take() {
            w.close(self.time);
        }
        self.dumpports_close();
    }
}
