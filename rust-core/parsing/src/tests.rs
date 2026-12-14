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
        "{}{}",
    ] {
        assert!(matches!(
            parse_manga_details(bad.into()),
            Err(MetadataError::InvalidJson { .. })
        ));
    }
    assert_eq!(
        parse_manga_details(vec![0; LIMIT + 1]),
        Err(MetadataError::TooLarge)
    );
}
