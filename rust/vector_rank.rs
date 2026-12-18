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

pub fn cosine_batch(query: &[u8], matrix: &[u8], count: usize) -> Result<Vec<u8>, &'static str> {
    const BAD: &str = "Invalid RAG vector batch";
    if query.is_empty() || query.len() % 8 != 0 || query.len() / 8 > MAX_DIM
        || !(1..=MAX_ROWS).contains(&count)
        || query.len().checked_mul(count) != Some(matrix.len()) {
        return Err(BAD);
    }
    let query: Vec<f64> = values(query).collect();
    let mut norm = Sum::default();
    let query_valid = query.iter().all(|&x| ordinary(x));
    if query_valid {
        for &x in &query { norm.add(x * x); }
    }
    let left_norm = norm.value().sqrt();
    let mut output = Vec::with_capacity(count * 8);
    for row in matrix.chunks_exact(query.len() * 8) {
        let mut score = f64::NAN; // explicit per-row fallback, never a ranked score
        if query_valid {
            let mut dot = Sum::default();
            let mut norm = Sum::default();
            let mut valid = true;
            for (&x, y) in query.iter().zip(values(row)) {
                if !ordinary(y) { valid = false; break; }
                dot.add(x * y);
                norm.add(y * y);
            }
            if valid {
                let right_norm = norm.value().sqrt();
                score = if left_norm == 0.0 || right_norm == 0.0 {
                    0.0
                } else {
                    dot.value() / (left_norm * right_norm)
                };
            }
        }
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
