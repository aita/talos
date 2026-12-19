//! Functional coverage database: saving, loading and merging the bin hit
//! counts of covergroup instances (IEEE 1800-2017 §19.9 `$set_coverage_db_name`,
//! `$load_coverage_db`; §40.3 `$coverage_save`, `$coverage_merge`,
//! `$coverage_get`, `$coverage_get_max`), `--coverage-db FILE` and
//! `talos cov merge|report`.
//!
//! The file format is Talos' own line-oriented text, tab separated, names last
//! (so they may contain spaces):
//!
//! ```text
//! talos-coverage 1
//! group	<covergroup type>
//! inst	<instance name>
//! item	point|cross	<at_least>	<weight>	<name>
//! bin	bin|default|ignore_bins|illegal_bins	<hits>	<name>
//! ```
//!
//! Merging adds the hits of bins with the same group, instance, item, kind
//! and name; anything new is appended. Loading into a running simulation adds
//! the stored hits to the live instances with the same group and instance
//! name (instances created later are matched when they are created); stored
//! instances that never match are kept and written again by the next save, so
//! data is not lost when databases of different tests are merged.
//!
//! This is a child module of `cover` so that it can use the runtime state.

use super::*;
use std::cell::RefCell;

#[derive(Debug, Clone, Default)]
pub struct DbItem {
    pub cross: bool,
    pub name: String,
    pub at_least: i64,
    pub weight: i64,
    /// (kind, name, hits)
    pub bins: Vec<(String, String, u64)>,
}

#[derive(Debug, Clone, Default)]
pub struct DbInst {
    pub group: String,
    pub name: String,
    pub items: Vec<DbItem>,
}

#[derive(Debug, Clone, Default)]
pub struct Db {
    pub insts: Vec<DbInst>,
}

impl Db {
    pub fn parse(text: &str) -> Result<Db, String> {
        let mut db = Db::default();
        let mut lines = text.lines().enumerate();
        match lines.next() {
            Some((_, l)) if l.trim() == "talos-coverage 1" => {}
            _ => return Err("not a Talos coverage database".into()),
        }
        let mut group = String::new();
        for (n, l) in lines {
            if l.trim().is_empty() || l.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = l.split('\t').collect();
            let bad = || format!("line {}: bad coverage database entry", n + 1);
            match f[0] {
                "group" if f.len() == 2 => group = f[1].to_string(),
                "inst" if f.len() == 2 => db.insts.push(DbInst { group: group.clone(), name: f[1].to_string(), items: vec![] }),
                "item" if f.len() == 5 => {
                    let i = db.insts.last_mut().ok_or_else(bad)?;
                    i.items.push(DbItem {
                        cross: f[1] == "cross",
                        at_least: f[2].parse().map_err(|_| bad())?,
                        weight: f[3].parse().map_err(|_| bad())?,
                        name: f[4].to_string(),
                        bins: vec![],
                    });
                }
                "bin" if f.len() == 4 => {
                    let it = db.insts.last_mut().and_then(|i| i.items.last_mut()).ok_or_else(bad)?;
                    it.bins.push((f[1].to_string(), f[3].to_string(), f[2].parse().map_err(|_| bad())?));
                }
                _ => return Err(bad()),
            }
        }
        Ok(db)
    }

    pub fn load(path: &str) -> Result<Db, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path, e))?;
        Db::parse(&t).map_err(|e| format!("{}: {}", path, e))
    }

    pub fn text(&self) -> String {
        let mut out = String::from("talos-coverage 1\n");
        let mut group: Option<&str> = None;
        for i in &self.insts {
            if group != Some(i.group.as_str()) {
                let _ = writeln!(out, "group\t{}", i.group);
                group = Some(&i.group);
            }
            let _ = writeln!(out, "inst\t{}", i.name);
            for it in &i.items {
                let _ = writeln!(out, "item\t{}\t{}\t{}\t{}", if it.cross { "cross" } else { "point" }, it.at_least, it.weight, it.name);
                for (k, n, h) in &it.bins {
                    let _ = writeln!(out, "bin\t{}\t{}\t{}", k, h, n);
                }
            }
        }
        out
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        std::fs::write(path, self.text()).map_err(|e| format!("{}: {}", path, e))
    }

    /// add the hits of `o` (same group, instance, item and bin)
    pub fn merge(&mut self, o: &Db) {
        for oi in &o.insts {
            let i = match self.insts.iter_mut().position(|i| i.group == oi.group && i.name == oi.name) {
                Some(p) => &mut self.insts[p],
                None => {
                    // keep instances of one group together
                    let at = self.insts.iter().rposition(|i| i.group == oi.group).map_or(self.insts.len(), |p| p + 1);
                    self.insts.insert(at, DbInst { group: oi.group.clone(), name: oi.name.clone(), items: vec![] });
                    &mut self.insts[at]
                }
            };
            for oit in &oi.items {
                let it = match i.items.iter_mut().position(|x| x.name == oit.name && x.cross == oit.cross) {
                    Some(p) => &mut i.items[p],
                    None => {
                        i.items.push(DbItem { bins: vec![], ..oit.clone() });
                        i.items.last_mut().unwrap()
                    }
                };
                for (k, n, h) in &oit.bins {
                    match it.bins.iter_mut().find(|b| b.0 == *k && b.1 == *n) {
                        Some(b) => b.2 += h,
                        None => it.bins.push((k.clone(), n.clone(), *h)),
                    }
                }
            }
        }
    }

    /// a coverage report of the database: per covergroup type and item the
    /// bins with hits summed over the instances
    pub fn report(&self) -> String {
        let mut out = String::from("=== functional coverage report (database) ===\n");
        let mut groups: Vec<&str> = Vec::new();
        for i in &self.insts {
            if !groups.contains(&i.group.as_str()) {
                groups.push(&i.group);
            }
        }
        let mut gsum = Vec::new();
        for g in groups {
            let insts: Vec<&DbInst> = self.insts.iter().filter(|i| i.group == g).collect();
            let mut items: Vec<DbItem> = Vec::new();
            for i in &insts {
                for it in &i.items {
                    match items.iter_mut().find(|x| x.name == it.name && x.cross == it.cross) {
                        Some(x) => {
                            for (k, n, h) in &it.bins {
                                match x.bins.iter_mut().find(|b| b.0 == *k && b.1 == *n) {
                                    Some(b) => b.2 += h,
                                    None => x.bins.push((k.clone(), n.clone(), *h)),
                                }
                            }
                        }
                        None => items.push(it.clone()),
                    }
                }
            }
            let covs: Vec<(i64, Option<f64>)> = items
                .iter()
                .map(|it| {
                    let bins: Vec<_> = it.bins.iter().filter(|b| b.0 == "bin").collect();
                    (it.weight, pct(bins.iter().filter(|b| covered(b.2, it.at_least)).count(), bins.len()))
                })
                .collect();
            let gc = wavg(covs.iter().cloned());
            gsum.push(gc);
            let names: Vec<&str> = insts.iter().map(|i| i.name.as_str()).collect();
            let _ = writeln!(out, "covergroup {}: {} (instance{}: {})", g, fmt_pct(Some(gc)), if names.len() == 1 { "" } else { "s" }, names.join(" "));
            for (it, (_, p)) in items.iter().zip(covs.iter()) {
                let nb = it.bins.iter().filter(|b| b.0 == "bin").count();
                let cv = it.bins.iter().filter(|b| b.0 == "bin" && covered(b.2, it.at_least)).count();
                let _ = writeln!(out, "  {} {}: {} ({}/{} bins covered)", if it.cross { "cross" } else { "coverpoint" }, it.name, fmt_pct(*p), cv, nb);
                let bins: Vec<(&'static str, String, u64)> = it
                    .bins
                    .iter()
                    .map(|(k, n, h)| {
                        let k: &'static str = match k.as_str() {
                            "bin" => "bin",
                            "default" => "default",
                            "ignore_bins" => "ignore_bins",
                            _ => "illegal_bins",
                        };
                        (k, n.clone(), *h)
                    })
                    .collect();
                report_bins(&mut out, &bins, it.at_least, "    ");
            }
        }
        let _ = writeln!(out, "total coverage: {}", fmt_pct(Some(wavg(gsum.iter().map(|g| (1, Some(*g)))))));
        out
    }
}

/// per-run database state
#[derive(Default)]
struct State {
    /// file written at the end of the simulation ($set_coverage_db_name, --coverage-db)
    name: Option<String>,
    /// loaded instances not (yet) matched by a live instance
    pending: Db,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// the item of instance `i` as a database entry
fn db_item(ty: &CgType, i: &Inst, it: usize) -> DbItem {
    let np = i.points.len();
    let (cross, name, o) = if it < np { (false, ty.points[it].name.clone(), &i.points[it].opts) } else { (true, ty.crosses[it - np].name.clone(), &i.crosses[it - np].opts) };
    let bins = item_bins(ty, i, it).into_iter().map(|(k, n, h)| (k.to_string(), n, h)).collect();
    DbItem { cross, name, at_least: o.at_least, weight: o.weight, bins }
}

/// the live coverage data as a database
fn snapshot(d: &Design, c: Option<&Cover>) -> Db {
    let mut db = Db::default();
    if let Some(c) = c {
        for g in 0..d.cover.groups.len() {
            for i in c.group_insts(d, g) {
                let ty = &d.cover.types[i.ty];
                db.insts.push(DbInst { group: group_name(d, g), name: i.name.clone(), items: (0..i.points.len() + i.crosses.len()).map(|it| db_item(ty, i, it)).collect() });
            }
        }
    }
    db
}

/// the name of a covergroup type in databases and reports
pub fn group_name(d: &Design, g: usize) -> String {
    d.cover.groups[g].clone()
}

/// add the hits of a stored instance to live instance `ii`
fn apply(d: &Design, c: &mut Cover, ii: usize, s: &DbInst) {
    let ty = &d.cover.types[c.insts[ii].ty];
    let i = &mut c.insts[ii];
    let np = i.points.len();
    for sit in &s.items {
        let it = if sit.cross { ty.crosses.iter().position(|x| x.name == sit.name).map(|x| np + x) } else { ty.points.iter().position(|p| p.name == sit.name) };
        let it = match it {
            Some(it) => it,
            None => continue,
        };
        if it < np {
            let p = &mut i.points[it];
            for (k, n, h) in &sit.bins {
                let list: Vec<&mut RBin> = match k.as_str() {
                    "bin" => p.bins.iter_mut().collect(),
                    "default" => p.dflt.iter_mut().chain(p.dseq.iter_mut()).collect(),
                    "ignore_bins" => p.ignore.iter_mut().collect(),
                    _ => p.illegal.iter_mut().collect(),
                };
                if let Some(b) = list.into_iter().find(|b| b.name == *n) {
                    b.hits += h;
                }
            }
        } else {
            let x = &ty.crosses[it - np];
            // names of the automatic cross bins
            let auto: Vec<String> = i.crosses[it - np].auto.iter().map(|(t, _)| cross_bin_name(x, ty, i, *t)).collect();
            let xi = &mut i.crosses[it - np];
            for (k, n, h) in &sit.bins {
                match k.as_str() {
                    "bin" => {
                        if let Some(b) = xi.user.iter_mut().find(|b| b.name == *n) {
                            b.hits += h;
                        } else if let Some(p) = auto.iter().position(|a| a == n) {
                            xi.auto[p].1 += h;
                        }
                    }
                    "ignore_bins" => {
                        if let Some(b) = xi.ignore.iter_mut().find(|b| b.name == *n) {
                            b.hits += h;
                        }
                    }
                    _ => {
                        if let Some(b) = xi.illegal.iter_mut().find(|b| b.name == *n) {
                            b.hits += h;
                        }
                    }
                }
            }
        }
    }
}

/// match pending stored instances against the live instances
fn apply_pending(d: &Design, c: &mut Cover) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let pend = std::mem::take(&mut s.pending.insts);
        for p in pend {
            let live = (0..c.insts.len()).find(|&ii| group_name(d, d.cover.types[c.insts[ii].ty].group) == p.group && c.insts[ii].name == p.name);
            match live {
                Some(ii) => apply(d, c, ii, &p),
                None => s.pending.insts.push(p),
            }
        }
    });
}

/// a covergroup instance was created: stored data for it is added
pub fn on_create(d: &Design, c: &mut Cover) {
    if STATE.with(|s| !s.borrow().pending.insts.is_empty()) {
        apply_pending(d, c);
    }
}

fn load_into(k: &mut Kernel, path: &str) -> Result<(), String> {
    let db = Db::load(path)?;
    STATE.with(|s| s.borrow_mut().pending.merge(&db));
    let d = k.d.clone();
    if let Some(c) = k.cover.as_mut() {
        apply_pending(&d, c);
    }
    Ok(())
}

fn save_to(k: &Kernel, path: &str) -> Result<(), String> {
    let mut db = snapshot(&k.d, k.cover.as_deref());
    STATE.with(|s| db.merge(&s.borrow().pending));
    db.save(path)
}

/// end of simulation: write the database named by $set_coverage_db_name or
/// --coverage-db (the option wins)
pub fn save_at_end(k: &Kernel, opt: Option<&str>) -> Result<(), String> {
    let name = opt.map(|s| s.to_string()).or_else(|| STATE.with(|s| s.borrow().name.clone()));
    match name {
        Some(n) => save_to(k, &n),
        None => Ok(()),
    }
}

/// covered and total bins of all covergroup types (bins of an item merged by
/// name over the instances, as in the report)
fn all_counts(k: &Kernel) -> (usize, usize) {
    let db = snapshot(&k.d, k.cover.as_deref());
    let mut cov = 0;
    let mut tot = 0;
    let mut seen: Vec<(String, bool, String, String)> = Vec::new();
    let mut hits: Vec<(u64, i64)> = Vec::new();
    for i in &db.insts {
        for it in &i.items {
            for (kd, n, h) in &it.bins {
                if kd != "bin" {
                    continue;
                }
                let key = (i.group.clone(), it.cross, it.name.clone(), n.clone());
                match seen.iter().position(|s| *s == key) {
                    Some(p) => hits[p].0 += h,
                    None => {
                        seen.push(key);
                        hits.push((*h, it.at_least));
                    }
                }
            }
        }
    }
    for (h, al) in hits {
        tot += 1;
        if covered(h, al) {
            cov += 1;
        }
    }
    (cov, tot)
}

/// `$__cg_db(op, ...)`: 0 set name, 1 load, 2 save(type, name), 3 merge(type, name),
/// 4 get_max(type, scope arguments), 5 get(type, scope arguments); the
/// scope arguments select instances for code coverage (see codecov.rs)
pub fn sysfunc(k: &mut Kernel, args: &[Expr]) -> Result<V, String> {
    const OK: i64 = 1;
    const ERROR: i64 = -1;
    const NOCOV: i64 = 0;
    let op = ev_i64(k, &args[0])?;
    let s = |k: &mut Kernel, e: &Expr| -> Result<String, String> { Ok(val::to_str(e.w, &ev(k, e)?)) };
    // code coverage types (FSM state, statement, toggle): no functional coverage data
    let no_data = |t: i64| matches!(t, 21 | 22 | 23);
    let r = match op {
        0 => {
            let n = s(k, &args[1])?;
            STATE.with(|st| st.borrow_mut().name = Some(n));
            OK
        }
        1 => {
            let n = s(k, &args[1])?;
            if let Err(e) = load_into(k, &n) {
                k.warn(&format!("$load_coverage_db: {}", e));
                ERROR
            } else {
                OK
            }
        }
        2 | 3 => {
            let t = ev_i64(k, &args[1])?;
            let n = s(k, &args[2])?;
            if no_data(t) {
                NOCOV
            } else if op == 2 {
                match save_to(k, &n) {
                    Ok(()) => OK,
                    Err(e) => {
                        k.warn(&format!("$coverage_save: {}", e));
                        ERROR
                    }
                }
            } else if !std::path::Path::new(&n).exists() {
                NOCOV
            } else {
                match load_into(k, &n) {
                    Ok(()) => OK,
                    Err(e) => {
                        k.warn(&format!("$coverage_merge: {}", e));
                        ERROR
                    }
                }
            }
        }
        _ => {
            let t = ev_i64(k, &args[1])?;
            if no_data(t) {
                crate::codecov::get(k, t, op == 4, &args[2..])?
            } else if k.cover.is_none() {
                NOCOV
            } else {
                let (c, tot) = all_counts(k);
                (if op == 4 { tot } else { c }) as i64
            }
        }
    };
    Ok(V::from_i64(32, r))
}

/// covered and total bins of item `it` of instance `ii` (instance coverage)
/// or of its covergroup type (bins merged by name over the instances); for
/// the whole covergroup (`it` None) the sums over its items
pub fn counts(d: &Design, c: &Cover, ii: usize, inst_only: bool, it: Option<usize>) -> (usize, usize) {
    let i = &c.insts[ii];
    let n = i.points.len() + i.crosses.len();
    let list: Vec<usize> = match it {
        Some(it) => vec![it],
        None => (0..n).filter(|it| item_opts(i, *it).map_or(true, |o| o.weight > 0)).collect(),
    };
    let mut cov = 0;
    let mut tot = 0;
    for it in list {
        let al = item_opts(i, it).map(|o| o.at_least).unwrap_or(1);
        if inst_only {
            let (a, b) = items(i).get(it).map(|x| x.1).unwrap_or((0, 0));
            cov += a;
            tot += b;
        } else {
            let insts = c.group_insts(d, d.cover.types[i.ty].group);
            let bins = merged_bins(&insts, it);
            cov += bins.iter().filter(|b| covered(b.1, al)).count();
            tot += bins.len();
        }
    }
    (cov, tot)
}
