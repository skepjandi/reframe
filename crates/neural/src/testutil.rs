//! Test-only helpers: a tiny ONNX writer so runtime glue is tested without any model file.

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn tag(field: u32, wire: u32, out: &mut Vec<u8>) {
    varint(u64::from(field << 3 | wire), out);
}

fn bytes_field(field: u32, data: &[u8], out: &mut Vec<u8>) {
    tag(field, 2, out);
    varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn int_field(field: u32, v: i64, out: &mut Vec<u8>) {
    tag(field, 0, out);
    varint(v as u64, out);
}

fn node(op: &str, inputs: &[&str], outputs: &[&str], ints_attr: Option<(&str, &[i64])>) -> Vec<u8> {
    let mut n = Vec::new();
    for i in inputs {
        bytes_field(1, i.as_bytes(), &mut n);
    }
    for o in outputs {
        bytes_field(2, o.as_bytes(), &mut n);
    }
    bytes_field(4, op.as_bytes(), &mut n);
    if let Some((name, values)) = ints_attr {
        let mut a = Vec::new();
        bytes_field(1, name.as_bytes(), &mut a);
        for v in values {
            int_field(8, *v, &mut a);
        }
        int_field(20, 7, &mut a);
        bytes_field(5, &a, &mut n);
    }
    n
}

fn value_info(name: &str, elem: i64, dims: &[i64]) -> Vec<u8> {
    let mut shape = Vec::new();
    for d in dims {
        let mut dim = Vec::new();
        int_field(1, *d, &mut dim);
        bytes_field(1, &dim, &mut shape);
    }
    let mut tensor = Vec::new();
    int_field(1, elem, &mut tensor);
    bytes_field(2, &shape, &mut tensor);
    let mut ty = Vec::new();
    bytes_field(1, &tensor, &mut ty);
    let mut vi = Vec::new();
    bytes_field(1, name.as_bytes(), &mut vi);
    bytes_field(2, &ty, &mut vi);
    vi
}

fn model(
    graph_nodes: &[Vec<u8>],
    inits: &[Vec<u8>],
    inputs: &[Vec<u8>],
    outputs: &[Vec<u8>],
) -> Vec<u8> {
    let mut g = Vec::new();
    for n in graph_nodes {
        bytes_field(1, n, &mut g);
    }
    bytes_field(2, b"g", &mut g);
    for i in inits {
        bytes_field(5, i, &mut g);
    }
    for i in inputs {
        bytes_field(11, i, &mut g);
    }
    for o in outputs {
        bytes_field(12, o, &mut g);
    }
    let mut m = Vec::new();
    int_field(1, 8, &mut m);
    let mut opset = Vec::new();
    int_field(2, 13, &mut opset);
    bytes_field(8, &opset, &mut m);
    bytes_field(7, &g, &mut m);
    m
}

/// U2-Net-shaped model: `out = mean over channels of the input`.
pub fn fake_matte() -> Vec<u8> {
    model(
        &[node("ReduceMean", &["x"], &["y"], Some(("axes", &[1])))],
        &[],
        &[value_info("x", 1, &[1, 3, 320, 320])],
        &[value_info("y", 1, &[1, 1, 320, 320])],
    )
}

/// Model whose output is the wrong size (`[1, 1]`), for error-path tests.
pub fn fake_matte_wrong_output() -> Vec<u8> {
    model(
        &[node(
            "ReduceMean",
            &["x"],
            &["y0"],
            Some(("axes", &[1, 2, 3])),
        )],
        &[],
        &[value_info("x", 1, &[1, 3, 320, 320])],
        &[value_info("y0", 1, &[1, 1, 1, 1])],
    )
}

/// Speech-like test signal: 200 Hz tone bursts over silence, deterministic.
pub fn tone(rate: u32, secs: f64, spans: &[(f64, f64)], amp: f32) -> Vec<f32> {
    let n = (secs * f64::from(rate)) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            if spans.iter().any(|(a, b)| t >= *a && t < *b) {
                amp * (2.0 * std::f64::consts::PI * 200.0 * t).sin() as f32
            } else {
                0.0
            }
        })
        .collect()
}
