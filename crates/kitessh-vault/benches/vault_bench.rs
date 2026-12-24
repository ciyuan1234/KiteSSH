#![allow(clippy::expect_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use kitessh_vault::crypto::{KdfParams, VaultCipher, derive_kek, generate_salt};
use std::hint::black_box;

fn bench_vault_crypto(c: &mut Criterion) {
    let cipher = VaultCipher::generate();
    let aad = b"550e8400-e29b-41d4-a716-446655440000:private_key";
    let pem = vec![b'A'; 1700]; // typical ED25519/RSA private key PEM size
    let encrypted = cipher.encrypt_with_aad(&pem, aad).expect("encrypt fixture");

    c.bench_function("aes256gcm_encrypt_1700b_with_aad", |b| {
        b.iter(|| {
            cipher
                .encrypt_with_aad(black_box(&pem), black_box(aad))
                .expect("encrypt")
        });
    });

    c.bench_function("aes256gcm_decrypt_1700b_with_aad", |b| {
        b.iter(|| {
            cipher
                .decrypt_with_aad(black_box(&encrypted), black_box(aad))
                .expect("decrypt")
        });
    });

    let salt = generate_salt();
    let mut group = c.benchmark_group("argon2id_kdf");
    group.sample_size(10);
    group.bench_function("production_64mib_t3_p1", |b| {
        b.iter(|| {
            derive_kek(
                black_box("example-master-password"),
                black_box(&salt),
                KdfParams::default(),
            )
            .expect("kdf")
        });
    });
    group.finish();
}

criterion_group!(benches, bench_vault_crypto);
criterion_main!(benches);
