use nexus_trust::merkle::{
    consistency_proof, inclusion_proof, leaf_hash, root, verify_consistency, verify_inclusion,
};
use nexus_trust::note::{Checkpoint, split_note};
use proptest::prelude::*;

proptest! {
    /// Alterar cualquier byte de cualquier elemento de una prueba la invalida.
    #[test]
    fn pruebas_alteradas_no_verifican(n in 2usize..200, i_seed in any::<usize>(), j_seed in any::<usize>(), bit in 0u8..8) {
        let all: Vec<[u8; 32]> = (0..n).map(|k| leaf_hash(&k.to_be_bytes())).collect();
        let i = i_seed % n;
        let r = root(&all);
        let mut p = inclusion_proof(i, &all).unwrap();
        prop_assume!(!p.is_empty());
        let j = j_seed % p.len();
        p[j][i_seed % 32] ^= 1 << bit;
        prop_assert!(verify_inclusion(&all[i], i as u64, n as u64, &p, &r).is_err());

        let m = 1 + (j_seed % (n - 1));
        let mut c = consistency_proof(m, &all).unwrap();
        let k = i_seed % c.len();
        c[k][j_seed % 32] ^= 1 << bit;
        prop_assert!(verify_consistency(m as u64, n as u64, &c, &root(&all[..m]), &r).is_err());
    }

    /// El analizador de notas nunca entra en pánico.
    #[test]
    fn notas_arbitrarias_no_provocan_panico(s in ".{0,300}") {
        let _ = split_note(&s);
        let _ = Checkpoint::parse_body(&s);
    }
}
