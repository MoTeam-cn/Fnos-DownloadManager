use crate::tokens::*;

#[test]
fn secret_shape_and_hash() {
    let secret = generate_secret();
    assert!(secret.starts_with("mdl_"));
    assert_eq!(secret.len(), 4 + 43);
    assert_eq!(secret_prefix(&secret).len(), 8);
    assert!(secret_prefix(&secret).starts_with("mdl_"));
    assert_eq!(hash_secret(&secret).len(), 32);
    assert_ne!(secret, generate_secret());
}
