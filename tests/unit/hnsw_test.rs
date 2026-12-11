use ecotokens::search::hnsw::HnswMeta;
use tempfile::TempDir;

#[cfg(test)]
mod tests {
    use super::*;

    // T011
    #[test]
    fn hnsw_meta_roundtrip() {
        let dir = TempDir::new().unwrap();
        let meta = HnswMeta {
            model_id: "all-MiniLM-L6-v2".to_string(),
            dimension: 384,
            vector_count: 42,
            indexed_at: "2026-05-01T00:00:00Z".to_string(),
        };
        meta.save(dir.path()).expect("save failed");

        let loaded = HnswMeta::load(dir.path()).expect("load returned None");
        assert_eq!(loaded.model_id, "all-MiniLM-L6-v2");
        assert_eq!(loaded.dimension, 384);
        assert_eq!(loaded.vector_count, 42);
    }

    // T019
    #[test]
    fn hnsw_build_search_cosine() {
        use ecotokens::search::hnsw::HnswIndex;

        // 10 synthetic 384-dim vectors; vector 0 is the query target
        let dim = 384;
        let mut data: Vec<(String, Vec<f32>)> = (0..10)
            .map(|i| {
                let mut v = vec![0.0f32; dim];
                v[i] = 1.0; // orthogonal unit vectors
                (format!("chunk_{i}"), v)
            })
            .collect();

        // Make vector 0 the "nearest" to a query close to it
        let index = HnswIndex::build(&data);

        let mut query = vec![0.0f32; dim];
        query[0] = 1.0; // identical to chunk_0

        let results = index.search(&query, 3);
        assert!(!results.is_empty(), "search returned no results");
        assert_eq!(results[0].0, "chunk_0", "top-1 should be chunk_0");

        // Drop unused mut
        let _ = &mut data;
    }

    // T020
    #[test]
    fn hnsw_save_load_roundtrip() {
        use ecotokens::search::hnsw::HnswIndex;

        let dir = TempDir::new().unwrap();
        let dim = 384;
        let data: Vec<(String, Vec<f32>)> = (0..5)
            .map(|i| {
                let mut v = vec![0.0f32; dim];
                v[i] = 1.0;
                (format!("c{i}"), v)
            })
            .collect();

        let index = HnswIndex::build(&data);
        index.save(dir.path()).expect("save failed");

        let loaded = HnswIndex::load(dir.path()).expect("load returned None");

        let mut query = vec![0.0f32; dim];
        query[2] = 1.0;

        let r1 = index.search(&query, 1);
        let r2 = loaded.search(&query, 1);
        assert_eq!(
            r1[0].0, r2[0].0,
            "results should be identical after roundtrip"
        );
    }

    // ── hnsw_index.bin format ────────────────────────────────────────────────

    use ecotokens::search::hnsw::{decode_vectors, encode_vectors};

    /// Bytes bincode 1.3 wrote for ids ["a", "bc"] and vectors
    /// [[1.0, -2.5], [0.5]], captured before the crate was removed. Indexes
    /// written by earlier versions must stay readable.
    const BINCODE_V1_BYTES: [u8; 63] = [
        2, 0, 0, 0, 0, 0, 0, 0, // 2 ids
        1, 0, 0, 0, 0, 0, 0, 0, 97, // "a"
        2, 0, 0, 0, 0, 0, 0, 0, 98, 99, // "bc"
        2, 0, 0, 0, 0, 0, 0, 0, // 2 vectors
        2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 32, 192, // [1.0, -2.5]
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 63, // [0.5]
    ];

    fn sample() -> (Vec<String>, Vec<Vec<f32>>) {
        (
            vec!["a".to_string(), "bc".to_string()],
            vec![vec![1.0, -2.5], vec![0.5]],
        )
    }

    #[test]
    fn hnsw_file_encodes_like_bincode_v1() {
        let (ids, vecs) = sample();
        assert_eq!(encode_vectors(&ids, &vecs), BINCODE_V1_BYTES);
    }

    #[test]
    fn hnsw_file_decodes_bincode_v1_bytes() {
        assert_eq!(decode_vectors(&BINCODE_V1_BYTES), Some(sample()));
    }

    #[test]
    fn hnsw_file_roundtrips_empty_and_unicode() {
        let ids = vec!["src/é.rs::f#fn".to_string(), String::new()];
        let vecs = vec![vec![], vec![-0.0, f32::MIN, f32::MAX]];
        let bytes = encode_vectors(&ids, &vecs);
        assert_eq!(decode_vectors(&bytes), Some((ids, vecs)));
        assert_eq!(
            decode_vectors(&encode_vectors(&[], &[])),
            Some((vec![], vec![]))
        );
    }

    #[test]
    fn hnsw_file_rejects_truncated_bytes() {
        for len in 0..BINCODE_V1_BYTES.len() {
            assert_eq!(decode_vectors(&BINCODE_V1_BYTES[..len]), None, "len {len}");
        }
    }

    #[test]
    fn hnsw_file_rejects_trailing_bytes() {
        let mut bytes = BINCODE_V1_BYTES.to_vec();
        bytes.push(0);
        assert_eq!(decode_vectors(&bytes), None);
    }

    #[test]
    fn hnsw_file_rejects_huge_counts_without_allocating() {
        // Claims u64::MAX ids in a 16-byte file.
        let mut bytes = u64::MAX.to_le_bytes().to_vec();
        bytes.extend_from_slice(&[0; 8]);
        assert_eq!(decode_vectors(&bytes), None);
        // Claims a 2^40-component vector.
        let mut bytes = encode_vectors(&[], &[]);
        bytes[8..16].copy_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&(1u64 << 40).to_le_bytes());
        assert_eq!(decode_vectors(&bytes), None);
    }

    #[test]
    fn hnsw_file_rejects_invalid_utf8_ids() {
        let mut bytes = BINCODE_V1_BYTES.to_vec();
        bytes[16] = 0xFF; // the "a" byte
        assert_eq!(decode_vectors(&bytes), None);
    }
}
