//! Bounded RAG cosine batches for the existing CPython 3.12 float-only path.
//! No database, text, model, network, or file operations.
#![forbid(unsafe_code)]

pub const MAX_DIM: usize = 8192;
pub const MAX_ROWS: usize = 64;

// Neumaier compensated addition, matching CPython 3.12 sum of float
// products. The operation order is deliberate; no fused multiply-add.
// Reference: CPython 3.12 Python/bltinmodule.c, builtin_sum_impl.
#[derive(Default)]
struct Sum {
    hi: f64,
    lo: f64,
}

impl Sum {
    fn add(&mut self, x: f64) {
        let next = self.hi + x;
        self.lo += if self.hi.abs() >= x.abs() {
            (self.hi - next) + x
        } else {
            (x - next) + self.hi
        };
        self.hi = next;
    }

    fn value(&self) -> f64 {
        self.hi + self.lo
    }
}

fn values(raw: &[u8]) -> impl Iterator<Item = f64> + '_ {
    raw.chunks_exact(8).map(|chunk| f64::from_le_bytes(chunk.try_into().unwrap()))
}

// Leave extreme or invalid inputs to the original Python implementation.
// Bound intermediate magnitudes, including tiny nonzero norms.
fn ordinary(v: f64) -> bool {
    v == 0.0 || (v.is_finite() && (1e-100..=1e100).contains(&v.abs()))
}

fn query_norm(query: &[f64]) -> Option<f64> {
    if !query.iter().all(|&x| ordinary(x)) { return None; }
    let mut norm = Sum::default();
    for &x in query { norm.add(x*x); }
    Some(norm.value().sqrt())
}
fn cosine_row(query: &[f64], left_norm: f64, row: impl Iterator<Item=f64>) -> Option<f64> {
    let mut dot = Sum::default();
    let mut norm = Sum::default();
    for (&x,y) in query.iter().zip(row) {
        if !ordinary(y) { return None; }
        dot.add(x*y);
        norm.add(y*y);
    }
    let right_norm = norm.value().sqrt();
    Some(if left_norm==0.0 || right_norm==0.0 {0.0}
         else {dot.value()/(left_norm*right_norm)})
}

/// Native numeric scoring for authorized, same-model embeddings.
/// None is unsupported input, never a zero relevance score. Scope, model
/// identity, source revision and ranking policy remain caller obligations.
pub fn blackchpok_cosine_scores(query: &[f64], rows: &[&[f64]]) -> Result<Vec<Option<f64>>, &'static str> {
    if query.is_empty() || query.len()>MAX_DIM || !(1..=MAX_ROWS).contains(&rows.len())
        || rows.iter().any(|r| r.len()!=query.len()) { return Err("Invalid RAG vector batch"); }
    let norm=query_norm(query);
    Ok(rows.iter().map(|r| norm.and_then(|n| cosine_row(query,n,r.iter().copied()))).collect())
}

/// Legacy wire path shares the same compensated arithmetic.
pub fn blackchpok_cosine_batch(query: &[u8], matrix: &[u8], count: usize) -> Result<Vec<u8>, &'static str> {
    if query.is_empty() || query.len()%8!=0 || query.len()/8>MAX_DIM
        || !(1..=MAX_ROWS).contains(&count) || query.len().checked_mul(count)!=Some(matrix.len()) {
        return Err("Invalid RAG vector batch");
    }
    let query:Vec<f64>=values(query).collect();
    let norm=query_norm(&query);
    let mut output=Vec::with_capacity(count*8);
    for row in matrix.chunks_exact(query.len()*8) {
        let score=norm.and_then(|n|cosine_row(&query,n,values(row))).unwrap_or(f64::NAN);
        output.extend_from_slice(&score.to_le_bytes());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wire(values: &[f64]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    #[test]
    fn exact_shapes_sign_zero_and_fallback() {
        let q = wire(&[1.0, 0.0]);
        let rows = wire(&[1.0,0.0, -1.0,0.0, 0.0,0.0, f64::NAN,1.0, 1e200,0.0]);
        let out = cosine_batch(&q, &rows, 5).unwrap();
        let scores: Vec<_> = values(&out).collect();
        assert_eq!(&scores[..3], &[1.0,-1.0,0.0]);
        assert!(scores[3].is_nan() && scores[4].is_nan());
        assert!(cosine_batch(&q, &rows, 4).is_err());
        assert!(cosine_batch(&[], &[], 1).is_err());
        assert!(cosine_batch(&q, &rows, MAX_ROWS+1).is_err());
        assert!(cosine_batch(&[0;7], &[0;7], 1).is_err());
    }
    #[test]
    fn compensated_cancellation() {
        let mut sum = Sum::default();
        for x in [1e16, 1.0, -1e16] { sum.add(x); }
        assert_eq!(sum.value(), 1.0);
    }
}

#[test]
fn native_scores_match_wire_and_refuse_invalid_shapes() {
    let q=[1.0,2.0,-3.0];
    let rows=[[1.0,2.0,-3.0],[-1.0,-2.0,3.0],[0.0;3],[f64::NAN,0.0,1.0]];
    let refs:Vec<&[f64]>=rows.iter().map(|r|r.as_slice()).collect();
    let direct=cosine_scores(&q,&refs).unwrap();
    let wire=|xs:&[f64]|xs.iter().flat_map(|x|x.to_le_bytes()).collect::<Vec<_>>();
    let matrix:Vec<u8>=rows.iter().flat_map(|r|wire(r)).collect();
    let raw=cosine_batch(&wire(&q),&matrix,rows.len()).unwrap();
    for (score,old) in direct.iter().zip(values(&raw)) {
        match score {Some(n)=>assert_eq!(n.to_bits(),old.to_bits()),None=>assert!(old.is_nan())}
    }
    assert!(direct[0].unwrap()>0.999999);
    assert!(direct[1].unwrap() < -0.999999);
    assert_eq!(direct[2],Some(0.0));
    assert_eq!(direct[3],None);
    assert!(cosine_scores(&q,&[&[1.0]]).is_err());
    assert_eq!(cosine_scores(&[f64::INFINITY],&[&[1.0]]).unwrap(),vec![None]);
}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_cosine_scores as cosine_scores;
pub use self::blackchpok_cosine_batch as cosine_batch;
