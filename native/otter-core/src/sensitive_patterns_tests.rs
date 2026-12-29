use super::super::*;

#[test]
fn detects_whole_numbers_next_to_unrelated_ocr_columns() {
    for (line, expected) in [
        ("14:30 13812345678", "13812345678"),
        ("01 13812345678 09", "13812345678"),
        ("01-13812345678", "13812345678"),
        ("(13812345678)", "13812345678"),
        ("3-4111111111111111", "4111111111111111"),
        ("2026-05-01 4111 1111 1111 1111", "4111 1111 1111 1111"),
        ("3 4111111111111111 2", "4111111111111111"),
    ] {
        let spans = find_spans(line);
        assert_eq!(spans.len(), 1, "{line}");
        assert_eq!(&line[spans[0].start..spans[0].end], expected);
    }
    assert!(find_spans("0138123456789 041111111111111119").is_empty());
}

#[test]
fn word_level_spans_preserve_labels_and_detect_expanded_patterns() {
    let auth = "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NSJ9.abcdef1234";
    let spans = find_spans(auth);
    assert_eq!(spans.len(), 1);
    assert_eq!(
        &auth[spans[0].start..spans[0].end],
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NSJ9.abcdef1234"
    );

    let env = "OPENAI_API_KEY=sk-proj-9f8a7b6c5d4e3f2a";
    let spans = find_spans(env);
    assert_eq!(spans.len(), 1);
    assert_eq!(
        &env[spans[0].start..spans[0].end],
        "sk-proj-9f8a7b6c5d4e3f2a"
    );

    let multi = "Email: dev+notes@example.test Phone: +86 138-0000-0000 Host: 10.24.0.8";
    let spans = find_spans(multi);
    assert_eq!(spans.len(), 3);
    assert_eq!(
        &multi[spans[0].start..spans[0].end],
        "dev+notes@example.test"
    );
    assert_eq!(&multi[spans[1].start..spans[1].end], "+86 138-0000-0000");
    assert_eq!(&multi[spans[2].start..spans[2].end], "10.24.0.8");

    let id = "ID 11010519491231002X bad 110105194912310020";
    let spans = find_spans(id);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].kind, SensitiveKind::IdNumber);
    assert_eq!(&id[spans[0].start..spans[0].end], "11010519491231002X");

    let card = "Card 4532 0151 1283 0366 invalid 4532 0151 1283 0367";
    let spans = find_spans(card);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].kind, SensitiveKind::BankCard);
    assert_eq!(&card[spans[0].start..spans[0].end], "4532 0151 1283 0366");
}

#[test]
fn clean_strings_and_perimeter_sampling_behave_safely() {
    for clean in [
        "task-selection",
        "版本 1.0.2   2026-12-12",
        "foo@localhost",
        "Basic Settings and Bearer authentication",
        "Never share your private key with anyone",
        "Token: 128000",
        "Password: Required",
        "token: Option<String>",
        "hero@2x.png",
        "v0.3.8.11",
        "version 1.2.3.4",
        "127.0.0.1",
        "1920 1080 144",
        "+2026-12-12",
        "密码：请勿泄露给他人",
    ] {
        assert!(find_spans(clean).is_empty(), "{clean}");
    }
    let pem = "-----BEGIN RSA PRIVATE KEY----- trailing";
    let spans = find_spans(pem);
    assert_eq!(spans.len(), 1);
    assert_eq!(
        &pem[spans[0].start..spans[0].end],
        "-----BEGIN RSA PRIVATE KEY-----"
    );
    let mut px = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            if (4..12).contains(&x) && (4..12).contains(&y) {
                px[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
            } else {
                px[i..i + 4].copy_from_slice(&[60, 40, 20, 255]);
            }
        }
    }
    assert_eq!(
        sample_perimeter_rgb(&px, 16, 16, [4., 4., 12., 12.]),
        [20, 40, 60]
    );
}
