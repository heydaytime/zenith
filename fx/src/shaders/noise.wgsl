struct FxLattice {
    cell: vec3i,
    i1: vec3f,
    i2: vec3f,
    x0: vec3f,
    x1: vec3f,
    x2: vec3f,
    x3: vec3f,
    w: vec4f,
}

fn fx_lattice_hash(cell: vec3i) -> u32 {
    let bits = bitcast<vec3u>(cell);
    return pcg((bits.x * 73856093u) ^ (bits.y * 19349663u) ^ (bits.z * 83492791u));
}

fn fx_bits_gradient(h: u32) -> vec3f {
    return vec3f(vec3u(h, h >> 3u, h >> 6u) & vec3u(7u)) * (1.0 / 3.5) - 1.0;
}

fn fx_lattice(p: vec3f) -> FxLattice {
    var lattice: FxLattice;
    let skewed = floor(p + dot(p, vec3f(1.0 / 3.0)));
    lattice.x0 = p - skewed + dot(skewed, vec3f(1.0 / 6.0));
    let g = step(lattice.x0.yzx, lattice.x0.xyz);
    let l = 1.0 - g;
    lattice.i1 = min(g.xyz, l.zxy);
    lattice.i2 = max(g.xyz, l.zxy);
    lattice.x1 = lattice.x0 - lattice.i1 + 1.0 / 6.0;
    lattice.x2 = lattice.x0 - lattice.i2 + 1.0 / 3.0;
    lattice.x3 = lattice.x0 - 0.5;
    lattice.cell = vec3i(skewed);
    let x = lattice;
    lattice.w = max(vec4f(0.6) - vec4f(dot(x.x0, x.x0), dot(x.x1, x.x1), dot(x.x2, x.x2), dot(x.x3, x.x3)), vec4f(0.0));
    return lattice;
}

fn fx_corner_hashes(lattice: FxLattice) -> vec4u {
    return vec4u(
        fx_lattice_hash(lattice.cell),
        fx_lattice_hash(lattice.cell + vec3i(lattice.i1)),
        fx_lattice_hash(lattice.cell + vec3i(lattice.i2)),
        fx_lattice_hash(lattice.cell + vec3i(1)),
    );
}

fn fx_potential(lattice: FxLattice, hashes: vec4u, shift: u32) -> vec4f {
    let g0 = fx_bits_gradient(hashes.x >> shift);
    let g1 = fx_bits_gradient(hashes.y >> shift);
    let g2 = fx_bits_gradient(hashes.z >> shift);
    let g3 = fx_bits_gradient(hashes.w >> shift);
    let w = lattice.w;
    let w2 = w * w;
    let w3 = w2 * w;
    let w4 = w2 * w2;
    let d = vec4f(dot(g0, lattice.x0), dot(g1, lattice.x1), dot(g2, lattice.x2), dot(g3, lattice.x3));
    let gradient = -8.0 * (w3.x * d.x * lattice.x0 + w3.y * d.y * lattice.x1 + w3.z * d.z * lattice.x2 + w3.w * d.w * lattice.x3)
        + w4.x * g0 + w4.y * g1 + w4.z * g2 + w4.w * g3;
    return vec4f(gradient, dot(w4, d)) * 32.0;
}

fn fx_simplex(p: vec3f) -> vec4f {
    let lattice = fx_lattice(p);
    return fx_potential(lattice, fx_corner_hashes(lattice), 0u);
}

fn fx_curl(p: vec3f) -> vec3f {
    let lattice = fx_lattice(p);
    let hashes = fx_corner_hashes(lattice);
    let a = fx_potential(lattice, hashes, 0u);
    let b = fx_potential(lattice, hashes, 9u);
    let c = fx_potential(lattice, hashes, 18u);
    return vec3f(c.y - b.z, a.z - c.x, b.x - a.y);
}
