//! Extended VCD port dumps (IEEE 1800-2017 §21.7.3, the format of §21.7.4):
//! `$dumpports`, `$dumpportsoff`, `$dumpportson`, `$dumpportsall`,
//! `$dumpportsflush` and `$dumpportslimit`.
//!
//! Each `$dumpports` call opens one file (default `dumpports.vcd`) with the
//! ports of the given module instances (of the top-level modules without a
//! scope). A port value is written as `p<states> <strength0> <strength1>
//! <id>`: one state character per bit, from the direction of the port (an
//! input is driven by the test fixture: D U N Z; an output by the module:
//! L H X T; an inout: 0 1 ? F) and the strengths of the 0 and 1 components
//! (6, strong, for driven values; 0 for high impedance). Values are written
//! at the end of each time step in which they changed.
//!
//! This is a child module of the kernel so that it can use the kernel state.

use super::*;

struct Port {
    var: VarId,
    /// 'i' input, 'o' output, 'b' inout
    dir: char,
    last: Option<V>,
}

pub(super) struct PortDump {
    file: String,
    out: std::io::BufWriter<std::fs::File>,
    ports: Vec<Port>,
    on: bool,
    /// $dumpportslimit: maximum file size in bytes
    limit: Option<u64>,
    bytes: u64,
    stopped: bool,
    last_time: Option<u64>,
}

impl PortDump {
    fn write(&mut self, s: &str) {
        if self.stopped {
            return;
        }
        if let Some(l) = self.limit {
            if self.bytes + s.len() as u64 > l {
                let _ = self.out.write_all(b"$comment dumpports limit reached $end\n");
                self.stopped = true;
                return;
            }
        }
        self.bytes += s.len() as u64;
        let _ = self.out.write_all(s.as_bytes());
    }
    fn time(&mut self, t: u64) {
        if self.last_time != Some(t) {
            self.last_time = Some(t);
            self.write(&format!("#{}\n", t));
        }
    }
}

/// the EVCD value of a port: states, strength of the 0 and 1 components
fn evcd_value(dir: char, w: u32, x: &V) -> String {
    let (lo, hi, un, tri) = match dir {
        'i' => ('D', 'U', 'N', 'Z'),
        'o' => ('L', 'H', 'X', 'T'),
        _ => ('0', '1', '?', 'F'),
    };
    let mut s = String::with_capacity(w as usize + 8);
    s.push('p');
    let (mut s0, mut s1) = (0, 0);
    for i in (0..w.max(1)).rev() {
        s.push(match x.bit(i) {
            (false, false) => {
                s0 = 6;
                lo
            }
            (true, false) => {
                s1 = 6;
                hi
            }
            (true, true) => {
                s0 = 6;
                s1 = 6;
                un
            }
            (false, true) => tri,
        });
    }
    format!("{} {} {}", s, s0, s1)
}

impl Kernel {
    /// `$dumpports(scope, ..., file)`
    pub(super) fn dumpports(&mut self, args: &[SysArg]) -> Result<(), String> {
        let mut scopes = Vec::new();
        let mut file = None;
        for a in args {
            match a {
                SysArg::Scope(s) => scopes.push(s.clone()),
                SysArg::E(e) if e.st || matches!(e.k, EK::Const(_)) => {
                    let mut ev = Ev::new(self);
                    let v = ev.eval(e)?;
                    file = Some(val::to_str(e.w, &v));
                }
                SysArg::E(_) => return Err("$dumpports: the scope arguments must be module instances".into()),
                _ => {}
            }
        }
        let file = file.filter(|f| !f.is_empty()).unwrap_or_else(|| "dumpports.vcd".to_string());
        if self.port_dumps.iter().any(|p| p.file == file) {
            // the file is being written already
            return Ok(());
        }
        let d = self.d.clone();
        if scopes.is_empty() {
            // the top-level modules
            scopes = d.insts.iter().filter(|i| !i.path.contains('.')).map(|i| i.path.clone()).collect();
        }
        let out = std::fs::File::create(&file).map_err(|e| format!("$dumpports: cannot create {}: {}", file, e))?;
        let mut pd = PortDump { file, out: std::io::BufWriter::new(out), ports: Vec::new(), on: true, limit: None, bytes: 0, stopped: false, last_time: None };
        let mut hdr = format!("$date\n\ttoday\n$end\n$version\n\tTalos {}\n$end\n$timescale\n\t{}\n$end\n", env!("CARGO_PKG_VERSION"), unit_str(d.precision));
        for s in &scopes {
            hdr.push_str(&format!("$scope module {} $end\n", s));
            if let Some(inst) = d.insts.iter().find(|i| &i.path == s) {
                for (name, dir, v) in &inst.ports {
                    let (Some(v), Some(dc)) = (
                        v,
                        match *dir {
                            "input" => Some('i'),
                            "output" => Some('o'),
                            "inout" => Some('b'),
                            _ => None,
                        },
                    ) else {
                        continue;
                    };
                    let var = &d.vars[*v as usize];
                    if var.kind != VKind::Logic || var.is_array() {
                        continue;
                    }
                    let size = if var.w == 1 { "1".to_string() } else { format!("[{}:0]", var.w - 1) };
                    hdr.push_str(&format!("$var port {} <{} {} $end\n", size, pd.ports.len(), name));
                    pd.ports.push(Port { var: *v, dir: dc, last: None });
                }
            }
            hdr.push_str("$upscope $end\n");
        }
        hdr.push_str("$enddefinitions $end\n");
        pd.write(&hdr);
        pd.time(self.time);
        pd.write("$dumpports\n");
        self.port_values(&mut pd, false);
        pd.write("$end\n");
        self.port_dumps.push(pd);
        Ok(())
    }

    /// all port values (`unknown`: as x, for $dumpportsoff)
    fn port_values(&mut self, pd: &mut PortDump, unknown: bool) {
        for i in 0..pd.ports.len() {
            let v = pd.ports[i].var;
            let w = self.d.vars[v as usize].w;
            let x = if unknown { V::xall(w) } else { self.get(v, 0) };
            let s = format!("{} <{}\n", evcd_value(pd.ports[i].dir, w, &x), i);
            pd.write(&s);
            pd.ports[i].last = if unknown { None } else { Some(x) };
        }
    }

    /// `$dumpportsoff`, `$dumpportson`, `$dumpportsall`, `$dumpportsflush`,
    /// `$dumpportslimit`: of the named file, or of every port dump
    pub(super) fn dumpports_control(&mut self, name: &str, args: &[SysArg]) -> Result<(), String> {
        let mut ev = Ev::new(self);
        let (limit, fa) = match name {
            "$dumpportslimit" => match args.first() {
                Some(SysArg::E(e)) => (Some(ev.eval(e)?.lo()), args.get(1)),
                _ => return Err("$dumpportslimit needs a file size".into()),
            },
            _ => (None, args.first()),
        };
        let file = match fa {
            Some(SysArg::E(e)) => {
                let v = ev.eval(e)?;
                Some(val::to_str(e.w, &v))
            }
            _ => None,
        };
        let mut all = std::mem::take(&mut self.port_dumps);
        for pd in all.iter_mut().filter(|p| file.as_ref().map_or(true, |f| f.is_empty() || *f == p.file)) {
            match name {
                "$dumpportslimit" => pd.limit = limit,
                "$dumpportsflush" => {
                    let _ = pd.out.flush();
                }
                "$dumpportsoff" if pd.on => {
                    // the changes of this time step so far are written first
                    self.port_step(pd);
                    pd.time(self.time);
                    pd.write("$dumpportsoff\n");
                    self.port_values(pd, true);
                    pd.write("$end\n");
                    pd.on = false;
                }
                "$dumpportson" if !pd.on => {
                    pd.on = true;
                    pd.time(self.time);
                    pd.write("$dumpportson\n");
                    self.port_values(pd, false);
                    pd.write("$end\n");
                }
                "$dumpportsall" if pd.on => {
                    pd.time(self.time);
                    pd.write("$dumpportsall\n");
                    self.port_values(pd, false);
                    pd.write("$end\n");
                }
                _ => {}
            }
        }
        all.append(&mut self.port_dumps);
        self.port_dumps = all;
        Ok(())
    }

    /// write the ports that changed
    fn port_step(&mut self, pd: &mut PortDump) {
        if !pd.on || pd.stopped {
            return;
        }
        for i in 0..pd.ports.len() {
            let v = pd.ports[i].var;
            let w = self.d.vars[v as usize].w;
            let x = self.get(v, 0);
            if pd.ports[i].last.as_ref().map_or(true, |l| !val::ceq(w, l, &x)) {
                pd.time(self.time);
                let s = format!("{} <{}\n", evcd_value(pd.ports[i].dir, w, &x), i);
                pd.write(&s);
                pd.ports[i].last = Some(x);
            }
        }
    }

    /// end of a time step: the changed port values
    pub(super) fn dumpports_step(&mut self) {
        let mut all = std::mem::take(&mut self.port_dumps);
        for pd in all.iter_mut() {
            self.port_step(pd);
        }
        self.port_dumps = all;
    }

    /// end of simulation
    pub(super) fn dumpports_close(&mut self) {
        let t = self.time;
        for pd in self.port_dumps.iter_mut() {
            pd.stopped = false;
            pd.limit = None;
            pd.write(&format!("$vcdclose #{} $end\n", t));
            let _ = pd.out.flush();
        }
        self.port_dumps.clear();
    }
}
