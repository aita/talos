//! The `width` rule of lint.rs: only the elaborator knows the widths of an
//! assignment before its value is fitted to the target. (Expressions are
//! elaborated once more for it, which `talos check` can afford.)

use super::*;

impl Elab {
    /// the bits the value of `e` needs (0: not known) and its width
    fn lint_need(&mut self, sc: &ScopeRef, e: &ast::Expr) -> Option<(u32, u32)> {
        let x = self.expr(sc, e).ok()?;
        Some((crate::lint::need(&x, &self.d), x.w))
    }

    pub(super) fn lint_width(&mut self, sc: &ScopeRef, lhs: &ast::Expr, rhs: &ast::Expr, l: Loc) {
        // (patterns and streams have rules of their own)
        if !crate::lint::on() || matches!(rhs.k, AK::Pattern(..) | AK::Stream(..) | AK::Tagged(..)) || matches!(lhs.k, AK::Stream(..) | AK::Pattern(..)) {
            return;
        }
        let Ok(t) = self.expr(sc, lhs) else { return };
        if t.real || t.st || t.ct.is_some() || t.cls.is_some() || t.w == 0 {
            return;
        }
        if let Some((n, _)) = self.lint_need(sc, rhs) {
            if n > t.w {
                let to = match show_name(lhs) {
                    n if n.contains("<expr>") => "the target".to_string(),
                    n => n,
                };
                crate::lint::warn(l, "width", format!("the value has {} bits, {} only {}: upper bits are lost", n, to, t.w));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lint_port(&mut self, sc: &ScopeRef, i: &ast::Inst, port: &str, dir: &str, pv: VarId, e: &ast::Expr, split: bool) {
        let var = &self.d.vars[pv as usize];
        if !crate::lint::on() || split || var.is_array() || var.kind != VKind::Logic || matches!(e.k, AK::Pattern(..)) {
            return;
        }
        let w = var.w;
        let Some((n, ew)) = self.lint_need(sc, e) else { return };
        let lost = if dir == "input" { n > w } else { n != 0 && ew < w };
        if lost {
            crate::lint::warn(i.loc, "width", format!("port {} of {} ({}) has {} bits, its connection {}: upper bits are lost", port, i.iname, i.mname, w, if dir == "input" { n } else { ew }));
        }
    }
}
