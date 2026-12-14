use super::*;
use proptest::prelude::*;
proptest! {
 #[test] fn arbitrary_json(bytes in proptest::collection::vec(any::<u8>(),0..2048)) {
 if let Ok(record) = parse_manga_details(bytes){prop_assert_eq!(parse_manga_details(serde_json::to_vec(&record).unwrap()),Ok(record));}
 }
 #[test] fn round_trip(title in any::<Option<String>>(), genre in proptest::collection::vec(".{0,20}",0..10),status in any::<i32>()){
 let record=MangaDetails{title,author:None,artist:Some("漫画".into()),description:Some("\n".into()),genre:Some(genre),status:Some(status)};
 prop_assert_eq!(parse_manga_details(serde_json::to_vec(&record).unwrap()),Ok(record));
 }
}
#[test]
fn reject_invalid() {
    for other in ["[]", "null"] {
        assert_eq!(
            parse_manga_details(other.into()),
            Err(MetadataError::ExpectedObject)
        );
    }
    for bad in [
        r#"{"title":"x","title":null}"#,
        r#"{"status":2147483648}"#,
        r#"{"genre":[null]}"#,
        r#"{"unknown":"field"}"#,
        "{}{}",
    ] {
        assert!(matches!(
            parse_manga_details(bad.into()),
            Err(MetadataError::InvalidJson { .. })
        ));
    }
    assert_eq!(
        parse_manga_details(vec![0xff]),
        Err(MetadataError::InvalidEncoding)
    );
    assert_eq!(
        parse_manga_details(vec![0; LIMIT + 1]),
        Err(MetadataError::TooLarge)
    );
}
#[test]
fn comic_fields() {
    for (code, label) in [
        "Unknown",
        "Ongoing",
        "Completed",
        "Licensed",
        "Publishing finished",
        "Cancelled",
        "On hiatus",
    ]
    .iter()
    .enumerate()
    {
        let fields = normalize_comic(
            Some(" A".into()),
            Some("A".into()),
            Some(" A".into()),
            Some(label.to_string()),
        );
        assert_eq!(fields.genre.as_deref(), Some("A, A"));
        assert_eq!(fields.status, code as i32);
    }
}
proptest! {
 #[test] fn normalize_twice(value in any::<String>()){
 let once=normalize_comic(Some(value.clone()),None,None,Some(value.clone()));
 let twice=normalize_comic(once.genre.clone(),None,None,Some(value));
 prop_assert_eq!(once,twice);
 }
}
#[test]
fn extracts_real_meta_not_script_or_comment() {
    let html = r#"<!-- <meta property='og:url' content='bad'> --><script>"<meta property=og:url content=fake>"</script><META content="https://example.invalid/a?x=1&amp;y=2" PROPERTY=og:url>"#;
    assert_eq!(
        extract_og_url(html.to_string()).unwrap().as_deref(),
        Some("https://example.invalid/a?x=1&y=2")
    );
    assert_eq!(
        extract_og_url("<meta property=og:url content=https://x.invalid/a>".into())
            .unwrap()
            .as_deref(),
        Some("https://x.invalid/a")
    );
    assert_eq!(
        extract_og_url("<meta property=og:image content=x>".into()).unwrap(),
        None
    );
}
proptest! { #[test] fn arbitrary_html_does_not_panic(html in ".{0,2048}"){prop_assert!(extract_og_url(html).is_ok());} }
proptest! {
    #[test]
    fn raw_text_boundaries(suffix in "[a-z]{1,10}", count in 0..256usize) {
        let html = format!("<script></script{suffix}><meta property=og:url content=bad></SCRIPT></meta property=og:url content=bad><meta property=og:url content='{}&amp;'>", "&".repeat(count));
        prop_assert_eq!(extract_og_url(html), Ok(Some("&".repeat(count + 1))));
    }
}

#[test]
fn first_matching_meta_wins() {
    for (first, expected) in [
        ("property=og:url", ""),
        ("property=OG:URL content=first", "first"),
    ] {
        let html = format!("<meta {first}><meta property=og:url content=second>");
        assert_eq!(extract_og_url(html), Ok(Some(expected.into())));
    }
}

#[test]
fn rejects_large_html() {
    assert_eq!(
        extract_og_url("x".repeat(LIMIT + 1)),
        Err(MetadataError::HtmlTooLarge)
    );
}
