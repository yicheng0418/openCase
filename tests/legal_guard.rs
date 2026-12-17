use opencase_core::legal_guard::*;
fn fixture() -> AdmissionRequest {
    AdmissionRequest { source: SourceKind::Synthetic, access: Access::Confirmed,
        purpose: Purpose::FixtureTesting, data_class: DataClass::NonPersonal,
        necessity: Finding::Confirmed, retention_days: 7 }
}
#[test]
fn valid_fixture_is_admitted() { assert_eq!(preview("synthetic:fixture-1", &fixture()), Ok(())); }
#[test]
fn denied_or_unknown_access_fails_closed() {
    for access in [Access::Denied, Access::Unknown] {
        let mut r = fixture(); r.access = access;
        assert_eq!(preview("synthetic:x", &r), Err(PolicyError::AccessNotConfirmed));
    }
}
#[test]
fn real_and_unknown_sources_are_not_enabled() {
    for source in [SourceKind::PublicWeb, SourceKind::Restricted, SourceKind::Unknown] {
        let mut r = fixture(); r.source = source;
        assert_eq!(preview("synthetic:x", &r), Err(PolicyError::UnsupportedSource));
    }
}
#[test]
fn personal_or_unknown_class_is_rejected() {
    for class in [DataClass::Personal, DataClass::Sensitive, DataClass::Minor, DataClass::Unknown] {
        let mut r = fixture(); r.data_class = class;
        assert_eq!(preview("synthetic:x", &r), Err(PolicyError::PersonalOrUnknownData));
    }
}
#[test]
fn missing_purpose_or_necessity_is_rejected() {
    let mut r = fixture(); r.purpose = Purpose::Unknown;
    assert_eq!(preview("synthetic:x", &r), Err(PolicyError::PurposeNotApproved));
    let mut r = fixture(); r.necessity = Finding::Unknown;
    assert_eq!(preview("synthetic:x", &r), Err(PolicyError::NecessityNotConfirmed));
}
#[test]
fn retention_has_strict_bounds() {
    for days in [0, MAX_RETENTION_DAYS + 1] {
        let mut r = fixture(); r.retention_days = days;
        assert_eq!(preview("synthetic:x", &r), Err(PolicyError::InvalidRetention));
    }
}
#[test]
fn urls_and_free_text_are_not_fixture_references() {
    for reference in ["https://example.invalid", "synthetic:", "synthetic:with spaces", "synthetic:a/b"] {
        assert_eq!(preview(reference, &fixture()), Err(PolicyError::InvalidReference));
    }
}
