//! `force` / `release` of elements of unpacked arrays (a child module of
//! `sim`): an element of an array of nets or variables named with constant
//! indices (IEEE 1800-2017 10.6.2), alone or as a member of a concatenation,
//! possibly through a constant bit or part select. The forced bits are kept
//! in `elem_force`, shared with VPI forces of elements (vpi_force_elem).

use super::*;

impl Kernel {
    /// execute force / release statement k on the element target `t`
    pub(super) fn force_elem_exec(&mut self, k: usize, release: bool, t: &Target) {
        let (v, off) = (t.var, t.off);
        let w = self.d.vars[v as usize].w;
        let key = (v, off);
        if !self.elem_force.contains_key(&key) {
            if release {
                return;
            }
            let under = self.get(v, off);
            self.elem_force.insert(key, ElemForce { fbits: vec![false; w as usize], fval: V::zero(w), under, owner: vec![None; w as usize] });
        }
        let reverts = self.release_reverts(v);
        let cur = self.get(v, off);
        let ef = self.elem_force.get_mut(&key).unwrap();
        let (a, b) = (t.lo.max(0) as usize, ((t.lo + t.n as i64).max(0) as usize).min(w as usize));
        for i in a..b {
            if release {
                if ef.fbits[i] {
                    ef.fbits[i] = false;
                    ef.owner[i] = None;
                    // a released variable keeps its value until the next
                    // assignment; a net goes back to its drivers at once
                    if !reverts {
                        val::set_bits(&mut ef.under, w, i as i64, 1, &val::get_bits(&cur, w, i as i64, 1));
                    }
                }
            } else {
                ef.fbits[i] = true;
                ef.owner[i] = Some((k as u32, t.lo));
            }
        }
        self.force_poked.push(v);
        if self.vpi_on {
            self.vpi_forces.push((v, release));
            self.vpi_changes.push((VarId::MAX, 0));
        }
        self.elem_force_update(key);
    }

    /// the value of force k changed: update the elements it still forces
    pub(super) fn force_elem_apply(&mut self, k: usize) {
        let keys: Vec<(VarId, usize)> = self.elem_force.iter().filter(|(_, ef)| ef.owner.iter().any(|o| matches!(o, Some((j, _)) if *j as usize == k))).map(|(key, _)| *key).collect();
        for key in keys {
            self.elem_force_update(key);
        }
    }

    /// recompute and store a forced element: its underlying value with the
    /// forced bits over it (the values of the force statements that own
    /// them, or the value forced through VPI); an element with no forced
    /// bit left is no longer forced
    fn elem_force_update(&mut self, key: (VarId, usize)) {
        let (v, off) = key;
        let w = self.d.vars[v as usize].w;
        let Some(ef) = self.elem_force.get(&key) else { return };
        let owners = ef.owner.clone();
        let mut fval = ef.fval.clone();
        for (i, o) in owners.iter().enumerate() {
            if let Some((k, lo)) = o {
                if *k == VPI_FORCE {
                    continue;
                }
                if let Some(fv) = self.d.forces[*k as usize].val {
                    let y = self.get(fv, 0);
                    let fw = self.d.vars[fv as usize].w;
                    val::set_bits(&mut fval, w, i as i64, 1, &val::get_bits(&y, fw, i as i64 - lo, 1));
                }
            }
        }
        let ef = self.elem_force.get_mut(&key).unwrap();
        ef.fval = fval;
        let mut y = ef.under.clone();
        for i in 0..w as usize {
            if ef.fbits[i] {
                val::set_bits(&mut y, w, i as i64, 1, &val::get_bits(&ef.fval, w, i as i64, 1));
            }
        }
        if !ef.fbits.iter().any(|f| *f) {
            self.elem_force.remove(&key);
        }
        self.put_raw(v, off, y);
    }
}
