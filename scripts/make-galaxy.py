# Builds ~/.graphify/galaxy/data.js: a NEBULA view of the global Graphify graph, shaped by the real code structure.
#   star  = a piece of code (node);  gas cloud = a code area (community);  nebula = an app (project).
#   Inside a community: force layout of its real call/import links. Communities: force layout of links between them.
#   Apps (layout A): placed by which shared libraries they use (similar apps sit together). Layout B: grouped by folder.
#   Folder groups: the parent folder of each project, or your own rules in ~/.graphify/galaxy/groups.json:
#   [["/Mobile Apps/", "Mobile Apps"], ["/Work/", "Client work"], ["/", "Everything else"]]  (first match wins, in this order)
# Run with: uv run --with igraph --with numpy python ~/.graphify/make-galaxy.py
import json, math, random, pathlib, collections, subprocess, os, time, re
import numpy as np, igraph as ig
random.seed(5); np.random.seed(5)
T0 = time.time()
H = pathlib.Path.home()/".graphify"
g = json.load(open(H/"global-graph.json"))
man = json.load(open(H/"global-manifest.json"))["repos"]
SH = "Shared libraries"
P = lambda x: str(x).replace("\\", "/")   # forward slashes on every OS
proot = {t: pathlib.Path(P(v["source_path"])).parent.parent for t, v in man.items()}
GF = H/"galaxy"/"groups.json"
RULES = json.load(open(GF)) if GF.exists() else None
def group(tag):
    p = P(proot.get(tag, ""))
    if not p: return SH
    if RULES:
        for k, v in RULES:
            if k in p + "/": return v
        return "Other"
    return pathlib.PurePosixPath(p).parent.name or "Projects"
by_repo = collections.defaultdict(list)
for n in g["nodes"]: by_repo[n.get("repo") or SH].append(n)
repos = sorted(by_repo, key=lambda r: (r != SH, -len(by_repo[r])))
RI = {r: i for i, r in enumerate(repos)}
GROUPS = [SH] + (list(dict.fromkeys(v for _, v in RULES)) if RULES else sorted({group(r) for r in by_repo if r != SH}, key=str.lower))
if any(group(r) not in GROUPS for r in by_repo if r != SH): GROUPS.append("Other")
rgroup = [GROUPS.index(group(r)) if r != SH else 0 for r in repos]
# ---------- dates (git first-add of each file, else file birth time) ----------
def file_dates(tag):
    root = proot.get(tag); d = {}
    if not root or not root.exists(): return d, None
    try:
        out = subprocess.run(["git", "-C", str(root), "log", "--diff-filter=A", "--format=@%at", "--name-only", "--relative", "--", "."], capture_output=True, text=True, timeout=120).stdout
        t = None
        for line in out.splitlines():
            if line.startswith("@"): t = int(line[1:])
            elif line.strip() and t: d[line.strip()] = t
    except Exception: pass
    return d, root
day = lambda ts: int(ts // 86400)
dates = {}
for r in repos:
    if r == SH: continue
    fd, root = file_dates(r); cache = {}
    for n in by_repo[r]:
        f = P(n.get("source_file") or "")
        if f not in cache:
            ts = fd.get(f)
            if ts is None and root:
                try: st = os.stat(root/f); ts = getattr(st, "st_birthtime", st.st_mtime)
                except Exception: ts = None
            cache[f] = ts
        dates[n["id"]] = cache[f]
known = [v for v in dates.values() if v]; t0 = min(known) if known else 0
# ---------- nodes / links ----------
idx, nodes = {}, []
for r in repos:
    for n in by_repo[r]:
        idx[n["id"]] = len(nodes); ts = dates.get(n["id"])
        loc = (n.get("source_location") or "").lstrip("L"); ln = int(loc) if loc.isdigit() else 0
        nodes.append([n.get("label", "")[:60], RI[r], P(n.get("source_file") or ""), n.get("community_name") or "", 0, day(ts) - day(t0) if ts else 0, ln])
N = len(nodes); comm = [0]*N
for n in g["nodes"]: comm[idx[n["id"]]] = n.get("community", 0)
deg = collections.Counter(); links = []; adj = collections.defaultdict(set)
for l in g["links"]:
    a, b = idx.get(l["source"]), idx.get(l["target"])
    if a is None or b is None or a == b: continue
    links += [a, b]; deg[a] += 1; deg[b] += 1; adj[a].add(b); adj[b].add(a)
for i in range(N): nodes[i][4] = deg[i]
SHI = RI.get(SH, -1)
def relax(P, R, iters=60, pad=1.08):
    """Push apart overlapping spheres (centres P[k,3], radii R[k])."""
    P = P.copy(); n = len(P)
    if n < 2: return P
    for _ in range(iters):
        d = P[:, None, :] - P[None, :, :]; dist = np.sqrt((d**2).sum(-1)) + 1e-6
        need = (R[:, None] + R[None, :])*pad; ov = np.clip(need - dist, 0, None); np.fill_diagonal(ov, 0)
        if ov.max() < 1e-3: break
        P += ((d/dist[..., None]) * ov[..., None]).sum(1)*0.5
        P -= P.mean(0)
    return P
def fr3d(n, edges, weights=None, niter=300):
    G = ig.Graph(n=n, edges=edges)
    lay = G.layout_fruchterman_reingold_3d(weights=weights, niter=niter) if edges else ig.Layout([(random.gauss(0,1), random.gauss(0,1), random.gauss(0,1)) for _ in range(n)])
    A = np.array(lay.coords, dtype=float); A -= A.mean(0)
    s = np.percentile(np.sqrt((A**2).sum(1)), 90) if n > 2 else 1; return A/(s or 1)
# ---------- 1) each app: communities laid out from real links ----------
local = np.zeros((N, 3)); projR = {}; commInfo = {}
for r in repos:
    if r == SH: continue
    ids = [idx[n["id"]] for n in by_repo[r]]; S = set(ids)
    members = collections.defaultdict(list)
    for i in ids: members[comm[i]].append(i)
    cl = sorted(members, key=lambda c: -len(members[c])); ci = {c: k for k, c in enumerate(cl)}
    w = collections.Counter()
    for i in ids:
        for j in adj[i]:
            if j in S and comm[j] != comm[i] and i < j: w[tuple(sorted((ci[comm[i]], ci[comm[j]])))] += 1
    E = list(w); W = [math.log1p(w[e]) for e in E]
    rc = np.array([3.0*math.sqrt(len(members[c])) + 5 for c in cl])
    CP = fr3d(len(cl), E, W, niter=500) * (rc.sum()**0.5) * 6 if len(cl) > 1 else np.zeros((1, 3))
    CP = relax(CP, rc*0.75, iters=80, pad=1.0) if len(cl) < 900 else CP
    for k, c in enumerate(cl):
        mem = members[c]; li = {i: q for q, i in enumerate(mem)}; Ms = set(mem)
        e = [(li[i], li[j]) for i in mem for j in adj[i] if j in Ms and i < j]
        Lc = fr3d(len(mem), e, niter=150 if len(mem) > 600 else 300) if len(mem) > 2 else np.random.normal(0, .5, (len(mem), 3))
        for q, i in enumerate(mem): local[i] = CP[k] + Lc[q]*rc[k]
        commInfo[(RI[r], c)] = (CP[k], rc[k], mem)
    cen = local[ids].mean(0); local[ids] -= cen
    for (rr, c), (p, rad, mem) in list(commInfo.items()):
        if rr == RI[r]: commInfo[(rr, c)] = (p - cen, rad, mem)
    projR[RI[r]] = float(np.percentile(np.sqrt((local[ids]**2).sum(1)), 92)) + 20
print(f"apps laid out in {time.time()-T0:.0f}s")
# ---------- 2) place apps ----------
libs = collections.defaultdict(set)
for i in range(N):
    if nodes[i][1] == SHI:
        for j in adj[i]:
            if nodes[j][1] != SHI: libs[nodes[j][1]].add(i)
apps = [RI[r] for r in repos if r != SH]
def place_apps(sub, scale=1.0):
    k = {a: q for q, a in enumerate(sub)}; E, W = [], []
    for x in sub:
        for y in sub:
            if x < y and libs[x] and libs[y]:
                s = len(libs[x] & libs[y]) / math.sqrt(len(libs[x])*len(libs[y]))
                if s > 0.12: E.append((k[x], k[y])); W.append(s*4)
                elif rgroup[x] == rgroup[y]: E.append((k[x], k[y])); W.append(0.35)   # same folder: gentle pull
    R = np.array([projR[a] for a in sub]); P = fr3d(len(sub), E, W, niter=800)
    r = np.sqrt((P**2).sum(1)) + 1e-6; P = P / r[:, None] * (r**0.55)[:, None]          # pull outliers in
    P *= R.mean() * 2.2 * math.sqrt(len(sub)) ** 0.9 * scale
    P[:, 1] *= 0.6
    return relax(P, R, iters=250, pad=1.05)
def world(appPos):
    W = np.zeros((N, 3))
    for a, p in appPos.items():
        for n in by_repo[repos[a]]: i = idx[n["id"]]; W[i] = local[i] + p
    for n in by_repo.get(SH, []):  # shared libraries sit between the apps that use them
        i = idx[n["id"]]; nb = [j for j in adj[i] if nodes[j][1] != SHI]
        W[i] = (W[nb].mean(0) if nb else np.zeros(3)) + np.random.normal(0, 35, 3)
    return W
PA = place_apps(apps); posA = {a: PA[q] for q, a in enumerate(apps)}
# B: one cluster per folder, clusters spread apart
posB = {}; galB = []; members = collections.defaultdict(list)
for a in apps: members[rgroup[a]].append(a)
gk = [k for k in range(1, len(GROUPS)) if members[k]]
clusters = {k: place_apps(members[k], 0.8) for k in gk}
gR = np.array([max(np.sqrt((clusters[k]**2).sum(1)) + np.array([projR[a] for a in members[k]])) for k in gk])
ang = np.linspace(0, 2*np.pi, len(gk), endpoint=False)
GC = np.stack([np.cos(ang), np.zeros(len(gk)), np.sin(ang)], 1) * gR.sum()/math.pi*1.1
GC = relax(GC, gR, iters=200, pad=1.15)
for q, k in enumerate(gk):
    for t, a in enumerate(members[k]): posB[a] = clusters[k][t] + GC[q]
    galB.append([GROUPS[k], round(GC[q][0]), round(GC[q][1]), round(GC[q][2]), round(gR[q])])
WA, WB = world(posA), world(posB)
# ---------- 3) gas clouds per code area (project-local, then placed per layout) ----------
gasL = []  # [lx,ly,lz,size,slot,kind,app]
for (a, c), (p, rad, mem) in commInfo.items():
    m = len(mem)
    if m < 4: continue
    slot = (hash((repos[a], c)) & 0xffff) % 5
    for _ in range(min(38, 3 + int(m*0.11))):
        i = random.choice(mem); q = local[i] + np.random.normal(0, rad*0.28, 3)
        gasL.append([*q, rad*random.uniform(2.2, 4.5), slot, 0, a])
    for _ in range(min(10, 1 + m//25)):
        q = p + np.random.normal(0, rad*0.8, 3); gasL.append([*q, rad*random.uniform(2.0, 4.0), slot, 1, a])
big = collections.defaultdict(list)
for (a, c), (p, rad, mem) in commInfo.items(): big[a].append((len(mem), p, (hash((repos[a], c)) & 0xffff) % 5))
for a in apps:
    cs = sorted(big[a], key=lambda t: -t[0])[:14]; m = sum(t[0] for t in cs) or 1
    for size_, p, slot in cs:   # app-scale clouds, centred on its biggest code areas, so each app reads as one nebula
        for _ in range(1 + int(5*size_/m)):
            gasL.append([*(p + np.random.normal(0, projR[a]*0.3, 3)), projR[a]*random.uniform(1.8, 3.4), slot, 0, a])
    for _ in range(2): gasL.append([*np.random.normal(0, projR[a]*0.15, 3), projR[a]*random.uniform(2.0, 2.8), a % 5, 2, a])
for _ in range(420):
    a = random.choices(apps, weights=[projR[x]**2 for x in apps])[0]
    q = np.random.normal(0, projR[a]*1.6, 3); q[1] *= 0.5
    gasL.append([*q, projR[a]*random.uniform(3.5, 7.5), 0, 3, a])
random.shuffle(gasL)
def gasWorld(pos): return [round(v, 1) for gl in gasL for v in (gl[0]+pos[gl[6]][0], gl[1]+pos[gl[6]][1], gl[2]+pos[gl[6]][2], gl[3], gl[4], gl[5], gl[6])]
def cen(pos):
    C = [None]*len(repos)
    for a in apps: C[a] = [round(float(pos[a][0])), round(float(pos[a][1])), round(float(pos[a][2])), round(projR[a])]
    if SHI >= 0: C[SHI] = [0, 0, 0, 300]
    return C
def bound(W): return round(float(np.percentile(np.sqrt((W**2).sum(1)), 85)))
data = {"roots": [P(proot[r]) if r in proot else "" for r in repos], "repos": repos, "groups": GROUPS, "rgroup": rgroup, "nodes": nodes, "links": links, "t0": day(t0),
        "comm": comm,
        "A": {"pos": [round(float(v), 1) for v in WA.ravel()], "cen": cen(posA), "gas": gasWorld(posA), "R": bound(WA)},
        "B": {"pos": [round(float(v), 1) for v in WB.ravel()], "cen": cen(posB), "gas": gasWorld(posB), "R": bound(WB), "gal": galB}}
# hotspot files (top 5% most connected code per project, vendored code left out) for the app's risky-edit warning
VEND = re.compile(r"(^|/)(vendor|node_modules|third_party|dist|build)/|\.min\.js$|three\.module|jquery|bundle\.js$", re.I)
hot = {}
for r in repos:
    ri = RI[r]
    if ri == SHI or r not in proot: continue
    ids = [i for i in range(N) if nodes[i][1] == ri and nodes[i][2] and not VEND.search(nodes[i][2])]
    if len(ids) < 20: continue
    cut = max(8, float(np.percentile([deg[i] for i in ids], 95)))
    for i in ids:
        if deg[i] >= cut:
            f = P(proot[r]) + "/" + nodes[i][2]
            if f not in hot or deg[i] > hot[f]["deg"]: hot[f] = {"repo": r, "name": nodes[i][0], "deg": deg[i]}
(H/"galaxy"/"hotspots.json").write_text(json.dumps(hot, separators=(",", ":")))
(H/"galaxy"/"data.js").write_text("window.GALAXY=" + json.dumps(data, separators=(",", ":")) + ";")
print(N, "stars,", len(links)//2, "links,", len(repos), "projects,", len(gasL), "gas clouds; done in", round(time.time()-T0), "s")
