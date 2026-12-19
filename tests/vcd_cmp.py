"""Compare the value changes of two VCD files per signal name (used by run_fst.sh)."""
import sys

def load(path):
    ids, width, sigs = {}, {}, {}
    scope, t = [], 0
    toks = open(path).read().split()
    i = 0
    while i < len(toks):
        w = toks[i]
        if w == '$scope':
            scope.append(toks[i + 2]); i += 4; continue
        if w == '$upscope':
            scope.pop(); i += 2; continue
        if w == '$var':
            size, code, name = int(toks[i + 2]), toks[i + 3], toks[i + 4]
            j = i + 5
            while toks[j] != '$end':
                j += 1
            full = '.'.join(scope + [name])
            ids.setdefault(code, []).append(full)
            width[full] = (toks[i + 1], size)
            i = j + 1; continue
        if w in ('$date', '$version', '$timescale', '$comment'):
            while toks[i] != '$end':
                i += 1
            i += 1; continue
        if w.startswith('#'):
            t = int(w[1:]); i += 1; continue
        if w.startswith('$'):
            i += 1; continue
        if w[0] in 'bBrR':
            val, code = w[1:], toks[i + 1]; i += 2
        else:
            val, code = w[0], w[1:]; i += 1
        for name in ids.get(code, []):
            kind, size = width[name]
            if w[0] in 'rR':
                v = 'nan' if val.lower() == 'nan' else '%.14g' % float(val)
            else:
                ext = val[0] if val[0] in 'xXzZ' else '0'
                v = (ext * size + val)[-size:].lower()
            hist = sigs.setdefault(name, [])
            if hist and hist[-1][0] == t:
                hist[-1] = (t, v)
            elif not hist or hist[-1][1] != v:
                hist.append((t, v))
    return sigs

a, b = load(sys.argv[1]), load(sys.argv[2])
bad = False
for k in sorted(set(a) | set(b)):
    # names in the FST carry the range: "a [3:0]"
    if a.get(k) != b.get(k):
        print('%s: %s != %s' % (k, a.get(k), b.get(k)))
        bad = True
sys.exit(1 if bad else 0)
