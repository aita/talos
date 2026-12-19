//! Elaboration severity tasks (a child module of `elab`): `$fatal`,
//! `$error`, `$warning` and `$info` written as module or generate items
//! (IEEE 1800-2017 20.11). They run while the scope that holds them is
//! elaborated, so only those of generate branches actually built report
//! anything. Their arguments are constant expressions formatted as by
//! `$sformatf`. `$warning` and `$info` print their message before the
//! simulation starts; `$error` and `$fatal` stop elaboration with it.

use super::*;

impl Elab {
    pub(super) fn elab_task(&mut self, sc: &ScopeRef, name: &'static str, args: &[ast::Expr], l: Loc) -> R<()> {
        // the first argument of $fatal is the finish number
        let msg_args = match (name, args.first()) {
            ("$fatal", Some(a)) if !matches!(a.k, AK::Str(_)) => &args[1..],
            _ => args,
        };
        let msg = if msg_args.is_empty() {
            String::new()
        } else {
            let call = ast::mk(AK::SysCall("$sformatf".into(), msg_args.iter().cloned().map(Some).collect()), l);
            let e = self.expr(sc, &call)?;
            let v = self.ceval(&e, l)?;
            val::to_str(e.w, &v)
        };
        let path = sc.borrow().path.clone();
        match name {
            "$fatal" | "$error" => err(l, format!("{} in {}: {}", name, path, msg)),
            _ => {
                let file = self.d.files.get(l.file as usize).cloned().unwrap_or_default();
                let sev = if name == "$warning" { "WARNING" } else { "INFO" };
                self.d.elab_msgs.push(format!("{}: {}:{}: {}", sev, file, l.line, msg));
                Ok(())
            }
        }
    }
}
