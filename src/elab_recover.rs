//! Going on after an elaboration error (see diag.rs): the error is
//! recorded and the item or statement left out. The names it would have
//! declared are remembered: an error in an item that uses one of them is
//! most likely a consequence, and is not reported.

use super::*;

#[derive(Default)]
pub(super) struct Poison {
    names: std::collections::HashSet<String>,
    /// an import failed: any name may come from it
    import: bool,
}

/// the state of the elaborator that an error leaves changed
pub(super) struct Point {
    depth: u32,
    func_depth: u32,
    let_depth: u32,
    in_fork: u32,
    in_vif_dispatch: u32,
    dead_code: u32,
    in_typedef: bool,
    stream_lv: bool,
    inst_split: Option<(i64, i64)>,
    cur_program: Option<u32>,
    port_alias: HashMap<String, VarId>,
    auto_locals: Option<Vec<VarId>>,
    static_autos: Option<Vec<VarId>>,
    dollar: Vec<Expr>,
    bind_this: Option<Expr>,
    tag_writes: usize,
}

/// a word of the text `s` is one of `names`
fn mentions(s: &str, names: &std::collections::HashSet<String>) -> bool {
    !names.is_empty() && s.split('"').any(|w| names.contains(w))
}

fn declared(it: &Item, out: &mut std::collections::HashSet<String>) {
    let mut add = |n: &str| {
        out.insert(n.to_string());
    };
    match it {
        Item::Decl(d) => add(&d.name),
        Item::Param(p) => add(&p.name),
        Item::Typedef(n, ..) | Item::Nettype(n, ..) => add(n),
        Item::Port(p) => add(&p.name),
        Item::Let(d) => add(&d.name),
        Item::Checker(d) => add(&d.unit.name),
        Item::CheckerInst(c) => add(&c.iname),
        Item::Inst(i) => add(&i.iname),
        Item::Covergroup(c) => add(&c.name),
        Item::Clocking { name: Some(n), .. } => add(n),
        Item::DpiImport(d) => add(&d.func.name),
        Item::Class(c) => add(&c.name),
        _ => {}
    }
}

impl Elab {
    /// the state to go back to after an error (None: errors are not collected)
    pub(super) fn recover_point(&self) -> Option<Box<Point>> {
        crate::diag::on().then(|| {
            Box::new(Point {
                depth: self.depth,
                func_depth: self.func_depth,
                let_depth: self.let_depth,
                in_fork: self.in_fork,
                in_vif_dispatch: self.in_vif_dispatch,
                dead_code: self.dead_code,
                in_typedef: self.in_typedef,
                stream_lv: self.stream_lv,
                inst_split: self.inst_split,
                cur_program: self.cur_program,
                port_alias: self.port_alias.clone(),
                auto_locals: self.auto_locals.clone(),
                static_autos: self.static_autos.clone(),
                dollar: self.dollar.clone(),
                bind_this: self.bind_this.clone(),
                tag_writes: self.tag_writes.len(),
            })
        })
    }

    fn restore(&mut self, p: Point) {
        self.depth = p.depth;
        self.func_depth = p.func_depth;
        self.let_depth = p.let_depth;
        self.in_fork = p.in_fork;
        self.in_vif_dispatch = p.in_vif_dispatch;
        self.dead_code = p.dead_code;
        self.in_typedef = p.in_typedef;
        self.stream_lv = p.stream_lv;
        self.inst_split = p.inst_split;
        self.cur_program = p.cur_program;
        self.port_alias = p.port_alias;
        self.auto_locals = p.auto_locals;
        self.static_autos = p.static_autos;
        self.dollar = p.dollar;
        self.bind_this = p.bind_this;
        self.tag_writes.truncate(p.tag_writes);
        self.out_post.clear();
    }

    /// record `e`, an error in the source `text` (Err: do not go on)
    fn record(&mut self, text: String, e: ElabError) -> R<()> {
        let named = ["undeclared", "unknown", "not found"].iter().any(|k| e.msg.contains(k));
        if mentions(&text, &self.poison.names) || (self.poison.import && named) {
            return Ok(());
        }
        if crate::diag::push(e.loc, &e.msg) {
            Ok(())
        } else {
            Err(e)
        }
    }

    /// item `it` of a scope failed (`decl`: while its names were declared)
    pub(super) fn item_failed(&mut self, it: &Item, e: ElabError, st: Option<Box<Point>>, decl: bool) -> R<()> {
        let Some(st) = st else { return Err(e) };
        self.restore(*st);
        self.record(format!("{:?}", it), e)?;
        if decl || matches!(it, Item::Inst(_)) {
            declared(it, &mut self.poison.names);
            self.poison.import |= matches!(it, Item::Import(..));
        }
        Ok(())
    }

    /// a statement of a block or subroutine
    pub(super) fn stmt_or_skip(&mut self, sc: &ScopeRef, s: &ast::Stmt) -> R<Stmt> {
        let st = self.recover_point();
        match self.stmt(sc, s) {
            Err(e) => {
                let Some(st) = st else { return Err(e) };
                self.restore(*st);
                self.record(format!("{:?}", s), e)?;
                Ok(Stmt::Null)
            }
            r => r,
        }
    }
}
