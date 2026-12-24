#![allow(non_snake_case)]
use super::{
    Booking, BookingError, PostingBookingError, TransactionBookingError, booked_lots,
    booking_test_err, booking_test_ok, reducing,
};

// These tests were lifted from:
// https://github.com/beancount/beancount/blob/master/beancount/parser/booking_full_test.py
//
// The meaning of the tags is similar to what was used there, but not identical.
//
// #ante is used for setting up previous positions
// #apply may occur on more than one transaction;  each one is an independent test with these common previous positions
// #ex is used to build an expected inventory, with each of possible multiple apply's being expected to result in the same
// #booked is currently ignored, but could be added
// #reduced is ignored because the limabean booking API does not expose this
// #apply-combined is a new tag;  all transactions tagged as such are combined into a single test

#[test]
fn test_augment__from_empty__no_cost__pos() {
    booking_test_ok(
        r#"
2015-10-01 * #apply
  Assets:Account           1 USD

2015-10-01 * #ex #booked #reduced
  Assets:Account           1 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__from_empty__no_cost__neg() {
    booking_test_ok(
        r#"
2015-10-01 * #apply
  Assets:Account          -1 USD

2015-10-01 * #ex #booked #reduced
  Assets:Account           -1 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__from_empty__at_cost__pos() {
    booking_test_ok(
        r#"
2015-10-01 * #apply
  Assets:Account          1 HOOL {100.00 USD}

2015-10-01 * #ex #booked
  Assets:Account          1 HOOL {100.00 USD, 2015-10-01}

2015-10-01 * #reduced
  'S Assets:Account       1 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__from_empty__at_cost__neg() {
    booking_test_ok(
        r#"
2015-10-01 * #apply
  Assets:Account          -1 HOOL {100.00 USD}

2015-10-01 * #ex #booked
  Assets:Account          -1 HOOL {100.00 USD, 2015-10-01}

2015-10-01 * #reduced
  'S Assets:Account       -1 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__from_empty__incomplete_cost__empty() {
    booking_test_err(
        r#"
2015-10-01 * #apply
  Assets:Account          1 HOOL {}

2015-10-01 * #booked
  error: "Failed to categorize posting"
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::CannotInferAnything),
    );
}

#[test]
fn test_augment__from_empty__incomplete_cost__with_currency() {
    booking_test_ok(
        r#"
2015-10-01 * #apply
  Assets:Account          1 HOOL {USD}

; ANOMALY: added ex
2015-10-01 * #ex #booked
  Assets:Account          1 HOOL {0 USD, 2015-10-01}

2015-10-01 * #reduced
  'S Assets:Account       1 HOOL {USD, 2015-10-01}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__no_cost() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          10 USD

2015-10-01 * #apply #booked #reduced
  Assets:Account          -5 USD

2015-10-01 * #ex
  Assets:Account           5 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__sign_change_simple() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account         10 HOOL {33.33 USD, 2016-01-01}

2016-05-08 * #apply
  Assets:Account        -13 HOOL {}

2016-05-08 * #booked
  error: "Not enough lots to reduce"

2016-01-01 * #ex
  Assets:Account         10 HOOL {33.33 USD, 2016-01-01}
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
    );
}

#[test]
fn test_reduce__no_match() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {123.45 USD, 2016-04-15}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {123.00 USD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {123.45 CAD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {123.45 USD, 2016-04-16}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {123.45 USD, "lot1"}

2016-05-02 * #booked
  error: "No position matches"
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::NoPositionMatches),
    );
}

#[test]
fn test_reduce__unambiguous() {
    booking_test_ok(
        r#"
2016-01-01 * #ante #ambi-matches
  Assets:Account          10 HOOL {115.00 USD, 2016-04-15, "lot1"}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {}

2016-05-02 * #booked #ambi-resolved #reduced
  Assets:Account          -5 HOOL {115.00 USD, 2016-04-15, "lot1"}

2016-01-01 * #ex
  Assets:Account           5 HOOL {115.00 USD, 2016-04-15, "lot1"}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__ambiguous__strict() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {115.00 USD, 2016-04-15, "lot1"}
  Assets:Account          10 HOOL {115.00 USD, 2016-04-15, "lot2"}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {115.00 USD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {USD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {2016-04-15}

2016-05-02 * #booked
  error: "Ambiguous matches"

2016-05-02 * #ex
  Assets:Account          10 HOOL {115.00 USD, 2016-04-15, "lot1"}
  Assets:Account          10 HOOL {115.00 USD, 2016-04-15, "lot2"}
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::AmbiguousMatches),
    );
}

#[test]
fn test_reduce__ambiguous__none() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {115.00 USD}
  Assets:Account           2 HOOL {116.00 USD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {117.00 USD}

2016-05-02 * #booked
  Assets:Account          -5 HOOL {117.00 USD, 2016-05-02}

2016-05-02 * #reduced
  'S Assets:Account        -5 HOOL {117.00 USD, 2016-05-02}

2016-01-01 * #ex
  Assets:Account           1 HOOL {115.00 USD, 2016-01-01}
  Assets:Account           2 HOOL {116.00 USD, 2016-01-01}
  Assets:Account          -5 HOOL {117.00 USD, 2016-05-02}
"#,
        Booking::None,
    );
}

#[test]
fn test_reduce__ambiguous__none__from_mixed() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {115.00 USD}
  Assets:Account          -2 HOOL {116.00 USD}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {117.00 USD}

2016-05-02 * #booked
  Assets:Account          -5 HOOL {117.00 USD, 2016-05-02}

2016-05-02 * #reduced
  'S Assets:Account        -5 HOOL {117.00 USD, 2016-05-02}

2016-01-01 * #ex
  Assets:Account           1 HOOL {115.00 USD, 2016-01-01}
  Assets:Account          -2 HOOL {116.00 USD, 2016-01-01}
  Assets:Account          -5 HOOL {117.00 USD, 2016-05-02}
"#,
        Booking::None,
    );
}

#[test]
fn test_reduce__other_currency() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           8 AAPL {115.00 USD, 2016-01-11}
  Assets:Account           8 HOOL {115.00 USD, 2016-01-10}

2016-01-01 * #ambi-matches
  Assets:Account           8 HOOL {115.00 USD, 2016-01-10}

2016-01-01 * #ambi-resolved
  Assets:Account          -5 HOOL {115.00 USD, 2016-01-10}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {115.00 USD}

2016-05-02 * #booked #reduced
  Assets:Account          -5 HOOL {115.00 USD, 2016-01-10}

2016-01-01 * #ex
  Assets:Account           8 AAPL {115.00 USD, 2016-01-11}
  Assets:Account           3 HOOL {115.00 USD, 2016-01-10}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__multiple_reductions() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           50 HOOL {115.00 USD, 2016-01-15}
  Assets:Account           50 HOOL {116.00 USD, 2016-01-16}

2016-05-02 * #apply
  Assets:Account          -40 HOOL {}
  Assets:Account          -35 HOOL {}

2016-05-02 * #booked
  Assets:Account          -40 HOOL {115.00 USD, 2016-01-15}
  Assets:Account          -10 HOOL {115.00 USD, 2016-01-15}
  Assets:Account          -25 HOOL {116.00 USD, 2016-01-16}

2016-01-01 * #ex
  Assets:Account           25 HOOL {116.00 USD, 2016-01-16}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__multiple_reductions_hifo() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           50 HOOL {115.00 USD, 2016-01-15}
  Assets:Account           50 HOOL {116.00 USD, 2016-01-16}
  Assets:Account           50 HOOL {114.00 USD, 2016-01-17}

2016-05-02 * #apply
  Assets:Account          -40 HOOL {}
  Assets:Account          -35 HOOL {}
  Assets:Account          -30 HOOL {}

2016-05-02 * #booked
  Assets:Account          -40 HOOL {116.00 USD, 2016-01-16}
  Assets:Account          -10 HOOL {116.00 USD, 2016-01-16}
  Assets:Account          -25 HOOL {115.00 USD, 2016-01-15}
  Assets:Account          -25 HOOL {115.00 USD, 2016-01-15}
  Assets:Account           -5 HOOL {114.00 USD, 2016-01-17}

2016-01-01 * #ex
  Assets:Account           45 HOOL {114.00 USD, 2016-01-17}
"#,
        Booking::Hifo,
    );
}

#[test]
fn test_reduce__multiple_reductions__competing__with_error() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account            5 HOOL {115.00 USD, 2016-01-15}

2016-05-02 * #apply
  Assets:Account           -4 HOOL {115.00 USD}
  Assets:Account           -4 HOOL {2016-01-15}

2016-05-02 * #booked
  error: "Not enough lots to reduce"
"#,
        Booking::Strict,
        BookingError::Posting(1, PostingBookingError::NotEnoughLotsToReduce),
    );
}

#[test]
fn test_reduce__multiple_reductions__overflowing__with_error() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account           50 HOOL {115.00 USD, 2016-01-15}
  Assets:Account           50 HOOL {116.00 USD, 2016-01-16}

2016-05-02 * #apply
  Assets:Account          -40 HOOL {}
  Assets:Account          -65 HOOL {}

2016-05-02 * #booked
  error: "Not enough lots to reduce"
"#,
        Booking::Fifo,
        BookingError::Posting(1, PostingBookingError::NotEnoughLotsToReduce),
    );
}

#[test]
fn test_reduce__multiple_reductions__no_error_because_total() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account            7 HOOL {115.00 USD, 2016-01-15}
  Assets:Account            4 HOOL {115.00 USD, 2016-01-16}
  Assets:Account            3 HOOL {117.00 USD, 2016-01-15}

2016-05-02 * #apply
  Assets:Account          -11 HOOL {115.00 USD}

2016-01-01 * #ambi-matches
  Assets:Account            7 HOOL {115.00 USD, 2016-01-15}
  Assets:Account            4 HOOL {115.00 USD, 2016-01-16}

2016-01-01 * #ambi-resolved #booked
  Assets:Account           -7 HOOL {115.00 USD, 2016-01-15}
  Assets:Account           -4 HOOL {115.00 USD, 2016-01-16}

; ANOMALY: added ex
2016-01-01 * #ex
  Assets:Account            3 HOOL {117.00 USD, 2016-01-15}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__reduction_with_same_currency_not_at_cost() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account   50 HOOL @ 14.33 USD

2016-05-02 * #apply
  Assets:Account  -40 HOOL {14.33 USD} @ 14.33 USD

2016-05-02 * #booked
  error: "No position matches"
"#,
        Booking::Fifo,
        BookingError::Posting(0, PostingBookingError::NoPositionMatches),
    );
}

#[test]
fn test_reduce__missing_units_number() {
    booking_test_ok(
        r#"
2016-01-01 * #ante

2016-05-02 * #apply
  Assets:Account              HOOL {115.00 USD}

2016-01-01 * #booked

; ANOMALY: added ex, units inferred as zero ???
2016-01-01 * #ex
  Assets:Account            0 HOOL {115.00 USD, 2016-05-02}
"#,
        Booking::Strict,
    );
}

// multiple {} lot reductions that must balance against buys at cost in another currency
#[test]
fn test_reduce_multiple_bracket_lots_then_buy_at_cost__balances() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Stocks:HOOL    10 HOOL {100.00 USD, 2016-01-01}
  Assets:Stocks:GOOG     5 GOOG {100.00 USD, 2016-01-01}

2016-06-01 * #apply #bal
  Assets:Stocks:HOOL   -10 HOOL {}
  Assets:Stocks:GOOG    -5 GOOG {}
  Assets:Stocks:AAPL    20 AAPL {75.00 USD}

2016-06-01 * #ex
  Assets:Stocks:AAPL    20 AAPL {75.00 USD, 2016-06-01}
"#,
        Booking::Fifo,
    );
}

// TODO self reductions tests:
// test_has_self_reductions__simple
// test_has_self_reductions__inverted_signs
// test_has_self_reductions__multiple
// test_has_self_reductions__reducing_without_cost
// test_has_self_reductions__augmenting_without_cost
// test_has_self_reductions__different_currency
// test_has_self_reductions__different_account
// test_has_self_reductions__total_replacement
// test_has_self_reductions__booking_method_allowed

// TODO more self reductions tests, also not handled by OG Beancount:
// test_reduce__augment_and_reduce_with_empty_balance
// test_reduce__augment_and_reduce_with_empty_balance__matching_pos
// test_reduce__augment_and_reduce_with_empty_balance__matching_neg
// test_reduce__augment_and_reduce_with_non_empty_balance

#[test]
fn test_ambiguous__NONE__matching_existing1() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {100.00 USD, 2015-10-01}

2015-01-01 * #ex
  Assets:Account          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__NONE__matching_existing2() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {101.00 USD, 2015-10-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          3 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__NONE__notmatching_nonmixed1() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply #booked
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}
"#,
        Booking::None,
    );
}

#[test]
fn test_ambiguous__NONE__notmatching_mixed1() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply #booked
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}
"#,
        Booking::None,
    );
}

#[test]
fn test_ambiguous__NONE__notmatching_mixed2() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply #booked
  Assets:Account          2 HOOL {102.00 USD, 2015-06-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}
  Assets:Account          2 HOOL {102.00 USD, 2015-06-01}
"#,
        Booking::None,
    );
}

#[test]
fn test_ambiguous__STRICT_1() {
    booking_test_err(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {102.00 USD}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {2015-06-01}

2015-06-01 * #booked
  error: "No position matches"

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::NoPositionMatches),
    );
}

#[test]
fn test_ambiguous__STRICT_2() {
    booking_test_err(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply
  Assets:Account         -6 HOOL {100.00 USD, 2015-10-01}

2015-06-01 * #booked
  error: "Not enough lots to reduce"

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          5 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
    );
}

#[test]
fn test_ambiguous__STRICT__mixed() {
    booking_test_err(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {102.00 USD, 2015-06-01}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {102.00 USD}

2015-06-01 * #apply
  Assets:Account         -2 HOOL {2015-06-01}

2015-06-01 * #booked
  error: "No position matches"

2015-01-01 * #ex
  Assets:Account          5 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::NoPositionMatches),
    );
}

#[test]
fn test_ambiguous__FIFO__no_match_against_any_lots() {
    booking_test_err(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account          0 HOOL {}

2015-02-22 * #reduced
  'S Assets:Account          0 HOOL {USD, 2015-02-22}

2015-02-22 * #booked

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
        // ANOMALY: error
        BookingError::Posting(0, PostingBookingError::CannotInferAnything),
    );
}

#[test]
fn test_ambiguous__FIFO__test_match_against_partial_first_lot() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -2 HOOL {}

2015-02-22 * #booked
  Assets:Account         -2 HOOL {100.00 USD, 2015-10-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_match_against_complete_first_lot() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -4 HOOL {}

2015-02-22 * #booked
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_partial_match_against_first_two_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -7 HOOL {}

2015-02-22 * #booked
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -3 HOOL {111.11 USD, 2015-10-02}

2015-01-01 * #ex
  Assets:Account          2 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_complete_match_against_first_two_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -9 HOOL {}

2015-02-22 * #booked
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}

2015-01-01 * #ex
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_partial_match_against_first_three_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -12 HOOL {}

2015-02-22 * #booked
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account         -3 HOOL {122.22 USD, 2015-10-03}

2015-01-01 * #ex
  Assets:Account          3 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_complete_match_against_first_three_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -15 HOOL {}

2015-02-22 * #booked
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}

2015-01-01 * #ex
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_ambiguous__FIFO__test_matching_more_than_is_available() {
    booking_test_err(
        r#"
2015-01-01 * #ante #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -16 HOOL {}

2015-02-22 * #booked
  error: "Not enough lots to reduce"
"#,
        Booking::Fifo,
        BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
    );
}

#[test]
fn test_ambiguous__LIFO__no_match_against_any_lots() {
    booking_test_err(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account          0 HOOL {}

2015-02-22 * #reduced
  'S Assets:Account          0 HOOL {USD, 2015-02-22}

2015-02-22 * #booked

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Lifo,
        // ANOMALY: error
        BookingError::Posting(0, PostingBookingError::CannotInferAnything),
    );
}

#[test]
fn test_ambiguous__LIFO__test_match_against_partial_first_lot() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -2 HOOL {}

2015-02-22 * #booked
  Assets:Account         -2 HOOL {122.22 USD, 2015-10-03}

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          4 HOOL {122.22 USD, 2015-10-03}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_match_against_complete_first_lot() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -6 HOOL {}

2015-02-22 * #booked
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}

2015-01-01 * #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_partial_match_against_first_two_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account         -7 HOOL {}

2015-02-22 * #booked
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}
  Assets:Account         -1 HOOL {111.11 USD, 2015-10-02}

2015-01-01 * #ex
  Assets:Account          4 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_complete_match_against_first_two_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -11 HOOL {}

2015-02-22 * #booked
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}

2015-01-01 * #ex
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_partial_match_against_first_three_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -12 HOOL {}

2015-02-22 * #booked
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account         -1 HOOL {100.00 USD, 2015-10-01}

2015-01-01 * #ex
  Assets:Account          3 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_complete_match_against_first_three_lots() {
    booking_test_ok(
        r#"
2015-01-01 * #ante
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -15 HOOL {}

2015-02-22 * #booked
  Assets:Account         -6 HOOL {122.22 USD, 2015-10-03}
  Assets:Account         -5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account         -4 HOOL {100.00 USD, 2015-10-01}

2015-01-01 * #ex
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_ambiguous__LIFO__test_matching_more_than_is_available() {
    booking_test_err(
        r#"
2015-01-01 * #ante #ex
  Assets:Account          5 HOOL {111.11 USD, 2015-10-02}
  Assets:Account          4 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          6 HOOL {122.22 USD, 2015-10-03}

2015-02-22 * #apply
  Assets:Account        -16 HOOL {}

2015-02-22 * #booked
  error: "Not enough lots to reduce"
"#,
        Booking::Lifo,
        // ANOMALY: error
        BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
    );
}

// TODO crossing is not supported in OG Beancount:
// test_ambiguous__FIFO__no_match_against_any_lots

// TODO Booking::Average is not supported
// test_ambiguous__AVERAGE__trivial1
// test_ambiguous__AVERAGE__trivial2
// test_ambiguous__AVERAGE__simple_merge2_match1
// test_ambiguous__AVERAGE__simple_merge2_match2
// test_ambiguous__AVERAGE__simple_merge2_match2_b
// test_ambiguous__AVERAGE__simple_merge3_match1
// test_ambiguous__AVERAGE__simple_merge2_insufficient
// test_ambiguous__AVERAGE__simple_merge2_insufficient_b
// test_ambiguous__AVERAGE__mixed_currencies__ambi
// test_ambiguous__AVERAGE__mixed_currencies__unambi_currency
// test_ambiguous__AVERAGE__mixed_currencies__unambi_currency__merging
// test_ambiguous__AVERAGE__mixed_currencies__unambi_cost_ccy__merging
// test_ambiguous__AVERAGE__mixed_currencies__unambi_cost__merging
// test_ambiguous__AVERAGE__mixed_currencies__unambi_date
// test_ambiguous__AVERAGE__mixed_currencies__unambi_with_merge

#[test]
fn test_augment__at_cost__same_date() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          1 HOOL {100.00 USD}

2015-10-01 * #apply
  Assets:Account          2 HOOL {100.00 USD}

2015-10-02 * #apply
  Assets:Account          2 HOOL {100.00 USD, 2015-10-01}

2015-11-01 * #ex
  Assets:Account          3 HOOL {100.00 USD, 2015-10-01}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__at_cost__different_date() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          1 HOOL {100.00 USD}

2015-10-02 * #apply
  Assets:Account          2 HOOL {100.00 USD}

2015-10-01 * #apply
  Assets:Account          2 HOOL {100.00 USD, 2015-10-02}

2015-11-01 * #ex
  Assets:Account          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          2 HOOL {100.00 USD, 2015-10-02}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_augment__at_cost__different_cost() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          1 HOOL {100.00 USD}

2015-10-01 * #apply
  Assets:Account          2 HOOL {101.00 USD}

2015-10-01 * #booked
  Assets:Account          2 HOOL {101.00 USD, 2015-10-01}

2015-11-01 * #ex
  Assets:Account          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Account          2 HOOL {101.00 USD, 2015-10-01}
"#,
        Booking::Strict,
    );
}

#[test]
fn test_strict_with_size_single() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          1 HOOL {101.00 USD}
  Assets:Account          2 HOOL {102.00 USD}

2015-10-02 * #apply
  Assets:Account         -1 HOOL {}

2015-10-02 * #booked
  Assets:Account         -1 HOOL {101.00 USD, 2015-10-01}

2015-11-04 * #ex
  Assets:Account          2 HOOL {102.00 USD, 2015-10-01}
"#,
        Booking::StrictWithSize,
    );
}

#[test]
fn test_strict_with_size_multiple() {
    booking_test_ok(
        r#"
2015-10-01 * #ante
  Assets:Account          2 HOOL {101.00 USD, 2014-06-02}
  Assets:Account          2 HOOL {102.00 USD, 2014-06-01}

2015-10-02 * #apply
  Assets:Account         -2 HOOL {}

2015-10-02 * #booked
  Assets:Account         -2 HOOL {102.00 USD, 2014-06-01}

2015-11-04 * #ex
  Assets:Account          2 HOOL {101.00 USD, 2014-06-02}
"#,
        Booking::StrictWithSize,
    );
}

#[test]
fn test_combined_augment__at_cost__different_cost() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          1 HOOL {100.00 USD}
  Assets:Other          -100.00 USD

2015-10-01 * "Held-at-cost, positive, different cost" #apply-combined
  Assets:Account1          2 HOOL {101.00 USD}
  Assets:Other          -204.00 USD

2015-10-01 * #booked
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -100.00 USD
  Assets:Account1          2 HOOL {101.00 USD, 2015-10-01}
  Assets:Other          -204.00 USD

2015-10-01 * #ex
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Account1          2 HOOL {101.00 USD, 2015-10-01}
  Assets:Other          -304.00 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_augment__at_cost__different_currency() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          1 HOOL {100.00 USD}
  Assets:Other          -100.00 USD

2015-10-01 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1          2 HOOL {100.00 CAD}
  Assets:Other          -200.00 CAD

2015-10-01 * #booked
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -100.00 USD
  Assets:Account1          2 HOOL {100.00 CAD, 2015-10-01}
  Assets:Other          -200.00 CAD

2015-10-01 * #ex
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Account1          2 HOOL {100.00 CAD, 2015-10-01}
  Assets:Other          -100.00 USD
  Assets:Other          -200.00 CAD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_augment__at_cost__different_label() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          1 HOOL {100.00 USD}
  Assets:Other          -100.00 USD

2015-10-01 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1          2 HOOL {100.00 USD, "lot1"}
  Assets:Other          -200.00 USD

2015-10-01 * #booked
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -100.00 USD
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01, "lot1"}
  Assets:Other          -200.00 USD

2015-10-01 * #ex
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01, "lot1"}
  Assets:Other          -300.00 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__no_cost() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          10 USD
  Assets:Other1           -10 USD

2015-10-01 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 USD
  Assets:Other2            1 USD

2015-10-01 * #booked
  Assets:Account1          10 USD
  Assets:Other1           -10 USD
  Assets:Account1          -1 USD
  Assets:Other2             1 USD

2015-10-01 * #ex
  Assets:Account1          9 USD
  Assets:Other1          -10 USD
  Assets:Other2            1 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_cost() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {100.00 USD}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__any_spec() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_cost__per() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {100.00}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_cost__total() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -2 HOOL {# 100.00 USD}
  Assets:Other        200.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           200.00 USD

2015-10-01 * #ex
  Assets:Account1          1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -100 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_currency() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {USD}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_date() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {2015-10-01}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_combined_reduce__same_label() {
    booking_test_ok(
        r#"
2015-10-01 * "Held-at-cost, positive" #apply-combined
  Assets:Account1          3 HOOL {100.00 USD, "6e425dd7b820"}
  Assets:Other       -300.00 USD

2015-10-02 * "Held-at-cost, positive, same cost" #apply-combined
  Assets:Account1         -1 HOOL {"6e425dd7b820"}
  Assets:Other        100.00 USD

2015-10-01 * #booked
  Assets:Account1          3 HOOL {100.00 USD, 2015-10-01, "6e425dd7b820"}
  Assets:Other          -300.00 USD
  Assets:Account1         -1 HOOL {100.00 USD, 2015-10-01, "6e425dd7b820"}
  Assets:Other           100.00 USD

2015-10-01 * #ex
  Assets:Account1          2 HOOL {100.00 USD, 2015-10-01, "6e425dd7b820"}
  Assets:Other          -200 USD
"#,
        Booking::Strict,
    );
}

#[test]
// https://github.com/tesujimath/limabean/issues/93
fn test_robin_hood() {
    booking_test_ok(
        r#"
2020-07-23 * "Bought 1 shares of ABCD" "" #apply #bal
  Assets:US:Robinhood:ABCD       1 ABCD {55.84 USD, 2020-07-23}
  Assets:US:Robinhood:Cash  -55.84 USD

2020-07-23 * "Bought 1 shares of ABCD" "" #ex #booked
  Assets:US:Robinhood:ABCD       1 ABCD {55.84 USD, 2020-07-23}
  Assets:US:Robinhood:Cash  -55.84 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_price_rounding() {
    booking_test_ok(
        r#"
2013-01-01 * "Buy CRA shares" #apply #bal
  Assets:CA:RBC-Investing:Taxable-CAD:Cash -1395.43 CAD @ 0.6861 USD
  Assets:US:TD:Checking

2013-01-01 * "Buy CRA shares" #ex #booked
  Assets:CA:RBC-Investing:Taxable-CAD:Cash -1395.43 CAD ; @ 0.6861 USD
  Assets:US:TD:Checking 957.40 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_reduce__date_spec__depleted_inventory() {
    // Posting 0 fully consumes the ante lot, so nothing is left for posting 1 to reduce: it
    // adds a short lot, whose cost is what balances the transaction.
    booking_test_ok(
        r#"
2024-12-13 * #ante
  Assets:Account     6.74 GC { 1 USD }
  Income:Other      -6.74 USD

2024-12-18 * #apply
  Assets:Account     -6.74 GC { 2024-12-13 }
  Assets:Account     -0.21 GC { 2024-12-18 }
  Income:Other        6.95 USD

2024-12-18 * #ex
  Assets:Account     -0.21 GC { 1 USD, 2024-12-18 }
  Income:Other        6.95 USD
  Income:Other       -6.74 USD
"#,
        Booking::Strict,
    );
}

#[test]
fn test_overflow__cost_weight() {
    booking_test_err(
        r#"
2024-01-01 * #apply
  Assets:Account     1000000000000000 HOOL { 1000000000000000 USD }
  Income:Other
"#,
        Booking::Strict,
        BookingError::Transaction(TransactionBookingError::Overflow),
    );
}

#[test]
fn test_overflow__price_weight() {
    booking_test_err(
        r#"
2024-01-01 * #apply
  Assets:Account     1000000000000000 HOOL @ 1000000000000000 USD
  Income:Other
"#,
        Booking::Strict,
        BookingError::Transaction(TransactionBookingError::Overflow),
    );
}

#[test]
fn test_overflow__sum_of_weights() {
    // each weight fits in a Decimal, but their sum does not
    booking_test_err(
        r#"
2024-01-01 * #apply
  Assets:Account     70000000000000000000000000000 USD
  Assets:Other       70000000000000000000000000000 USD
  Income:Other
"#,
        Booking::Strict,
        BookingError::Transaction(TransactionBookingError::Overflow),
    );
}

#[test]
fn test_reduce__several_lots_fifo__other_currency_unchanged() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          10 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          10 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          -15 HOOL {}

2016-05-02 * #booked
  Assets:Account          -10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          -5 HOOL {120.00 USD, 2016-01-02}

2016-01-01 * #ex
  Assets:Account          5 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          10 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__several_lots_lifo__other_currency_unchanged() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          10 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          10 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          -15 HOOL {}

2016-05-02 * #booked
  Assets:Account          -10 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          -5 HOOL {120.00 USD, 2016-01-02}

2016-01-01 * #ex
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          5 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_reduce__several_lots_hifo__other_currency_unchanged() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          10 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          10 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          -15 HOOL {}

2016-05-02 * #booked
  Assets:Account          -10 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          -5 HOOL {110.00 USD, 2016-01-03}

2016-01-01 * #ex
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          5 HOOL {110.00 USD, 2016-01-03}
  Assets:Account          5 MSFT {50.00 USD, 2016-01-01}
  Assets:Account          7 MSFT {60.00 USD, 2016-01-02}
"#,
        Booking::Hifo,
    );
}

// a zero position makes a short sale of something not held an addition, so it must
// outlive a sale over several lots earlier in the same transaction
#[test]
fn test_reduce__several_lots__zero_position_kept_for_short_sale() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           0 AAPL
  Assets:Account          10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          10 HOOL {120.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account         -15 HOOL {USD}
  Assets:Account          -4 AAPL {200.00 USD}

2016-05-02 * #booked
  Assets:Account         -10 HOOL {100.00 USD, 2016-01-01}
  Assets:Account          -5 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          -4 AAPL {200.00 USD, 2016-05-02}

2016-01-01 * #ex
  Assets:Account           0 AAPL
  Assets:Account           5 HOOL {120.00 USD, 2016-01-02}
  Assets:Account          -4 AAPL {200.00 USD, 2016-05-02}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__short_lots_fifo() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account         -10 HOOL {3.00 USD, 2016-01-02}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-03}

2016-05-02 * #apply
  Assets:Account          14 HOOL {}

2016-05-02 * #booked
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account           4 HOOL {3.00 USD, 2016-01-02}

2016-01-01 * #ex
  Assets:Account          -6 HOOL {3.00 USD, 2016-01-02}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-03}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__short_lots_lifo() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account         -10 HOOL {3.00 USD, 2016-01-02}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-03}

2016-05-02 * #apply
  Assets:Account          14 HOOL {}

2016-05-02 * #booked
  Assets:Account          10 HOOL {2.00 USD, 2016-01-03}
  Assets:Account           4 HOOL {3.00 USD, 2016-01-02}

2016-01-01 * #ex
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -6 HOOL {3.00 USD, 2016-01-02}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_reduce__short_lots_hifo() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account         -10 HOOL {3.00 USD, 2016-01-02}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-03}

2016-05-02 * #apply
  Assets:Account          14 HOOL {}

2016-05-02 * #booked
  Assets:Account          10 HOOL {3.00 USD, 2016-01-02}
  Assets:Account           4 HOOL {2.00 USD, 2016-01-03}

2016-01-01 * #ex
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -6 HOOL {2.00 USD, 2016-01-03}
"#,
        Booking::Hifo,
    );
}

#[test]
fn test_reduce__short_lots__not_enough() {
    for method in [Booking::Fifo, Booking::Lifo, Booking::Hifo] {
        booking_test_err(
            r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          21 HOOL {}
"#,
            method,
            BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
        );
    }
}

// an account can hold lots of both signs: FIFO, LIFO and HIFO consume only those opposite in
// sign to the posting
#[test]
fn test_reduce__lots_of_both_signs__only_the_opposite_sign_is_consumed() {
    for method in [Booking::Fifo, Booking::Lifo, Booking::Hifo] {
        booking_test_ok(
            r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -3 HOOL {2.00 USD, 2016-01-01}

2016-05-02 * #apply
  Assets:Account           2 HOOL {}

2016-05-02 * #booked
  Assets:Account           2 HOOL {2.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -1 HOOL {2.00 USD, 2016-01-01}
"#,
            method,
        );
        booking_test_ok(
            r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -3 HOOL {2.00 USD, 2016-01-01}

2016-05-02 * #apply
  Assets:Account          -7 HOOL {}

2016-05-02 * #booked
  Assets:Account          -7 HOOL {1.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account           3 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          -3 HOOL {2.00 USD, 2016-01-01}
"#,
            method,
        );
        // too much, then lots of its own sign only: the cost names no lot to consume
        for posting in ["-11 HOOL {}", "4 HOOL {}", "-1 HOOL {2.00 USD}"] {
            booking_test_err(
                &format!(
                    r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {{1.00 USD, 2016-01-01}}
  Assets:Account          -3 HOOL {{2.00 USD, 2016-01-01}}

2016-05-02 * #apply
  Assets:Account          {posting}
"#
                ),
                method,
                BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
            );
        }
    }
}

// a posting whose currency is inferred (`{}`) keeps its place in its currency group: it takes
// the oldest lot here, before the posting which names that lot
#[test]
fn test_order__inferred_posting_keeps_its_place_in_its_group() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account          10 HOOL {2.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account         -10 HOOL {}
  Assets:Account         -10 HOOL {1.00 USD}
"#,
        Booking::Fifo,
        BookingError::Posting(1, PostingBookingError::NoPositionMatches),
    );
}

// whether a posting reduces is judged on what was held before the transaction and what its own
// currency group has done, not on what another group bought
#[test]
fn test_reduce__currency_groups__another_groups_purchase_is_not_reduced() {
    for postings in [
        ["5 HOOL {1.00 USD}", "-3 HOOL {1.00 CAD}"],
        ["-3 HOOL {1.00 CAD}", "5 HOOL {1.00 USD}"],
    ] {
        let [first, second] = postings;
        booking_test_ok(
            &format!(
                r#"
2016-05-02 * #apply
  Assets:Account          {first}
  Assets:Account          {second}

2016-05-02 * #ex
  Assets:Account          {first}
  Assets:Account          {second}
"#
            ),
            Booking::Strict,
        );
    }
}

// nor on what another group bought back
#[test]
fn test_reduce__currency_groups__another_groups_buy_back_does_not_count() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD}

2016-05-02 * #apply
  Assets:Account          10 HOOL {1.00 USD}
  Assets:Account           5 HOOL {1.00 CAD}
"#,
        Booking::Strict,
        BookingError::Posting(1, PostingBookingError::NoPositionMatches),
    );
}

#[test]
fn test_augment__after_selling_out__more_is_sold_short() {
    for first in ["-10 HOOL {1.00 USD}", "-10 HOOL {}"] {
        booking_test_ok(
            &format!(
                r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {{1.00 USD, 2016-01-01}}

2016-05-02 * #apply
  Assets:Account          {first}
  Assets:Account          -5 HOOL {{2.00 USD}}
  Assets:Account          -2 HOOL {{2.00 USD}}

2016-05-02 * #booked
  Assets:Account          -10 HOOL {{1.00 USD, 2016-01-01}}
  Assets:Account          -5 HOOL {{2.00 USD, 2016-05-02}}
  Assets:Account          -2 HOOL {{2.00 USD, 2016-05-02}}

2016-01-01 * #ex
  Assets:Account          -7 HOOL {{2.00 USD, 2016-05-02}}
"#
            ),
            Booking::Strict,
        );
    }
}

#[test]
fn test_augment__after_buying_back_all__more_is_bought() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account         -10 HOOL {1.00 USD, 2016-01-01}
  Assets:Account         -10 HOOL {2.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          20 HOOL {}
  Assets:Account           5 HOOL {3.00 USD}

2016-01-01 * #ex
  Assets:Account           5 HOOL {3.00 USD, 2016-05-02}
"#,
        Booking::Fifo,
    );
}

// selling out in one currency group does not make another group's sale an addition
#[test]
fn test_reduce__currency_groups__another_groups_sale_does_not_count() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 USD}

2016-05-02 * #apply
  Assets:Account         -10 HOOL {1.00 USD}
  Assets:Account          -5 HOOL {1.00 CAD}
"#,
        Booking::Strict,
        BookingError::Posting(1, PostingBookingError::NoPositionMatches),
    );
}

// a group sells out and goes on in an account which an earlier group has already changed
#[test]
fn test_augment__after_selling_out__in_an_account_an_earlier_group_changed() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 USD, 2016-01-01}

2016-05-02 * #apply
  Assets:Account           1 AAPL {3.00 CAD}
  Assets:Account         -10 HOOL {1.00 USD}
  Assets:Account          -5 HOOL {2.00 USD}

2016-01-01 * #ex
  Assets:Account           1 AAPL {3.00 CAD, 2016-05-02}
  Assets:Account          -5 HOOL {2.00 USD, 2016-05-02}
"#,
        Booking::Strict,
    );
}

// enough runs that an order which changes from one run to the next cannot pass by luck
const ORDER_RUNS: usize = 200;

#[test]
fn test_order__errors_in_two_currency_groups() {
    for _ in 0..ORDER_RUNS {
        booking_test_err(
            r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {1.00 USD}
  Assets:Account           1 AAPL {1.00 EUR}

2016-05-02 * #apply
  Assets:Account          -5 HOOL {1.00 USD}
  Assets:Account          -1 AAPL {2.00 EUR}
"#,
            Booking::Strict,
            BookingError::Posting(0, PostingBookingError::NotEnoughLotsToReduce),
        );
        booking_test_err(
            r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {1.00 USD}
  Assets:Account           1 AAPL {1.00 EUR}

2016-05-02 * #apply
  Assets:Account          -1 AAPL {2.00 EUR}
  Assets:Account          -5 HOOL {1.00 USD}
"#,
            Booking::Strict,
            BookingError::Posting(0, PostingBookingError::NoPositionMatches),
        );
    }
}

#[test]
fn test_order__auto_post_multiple_buckets_lists_currencies_as_written() {
    for _ in 0..ORDER_RUNS {
        booking_test_err(
            r#"
2016-05-02 * #apply
  Assets:Account           1 USD
  Assets:Account           1 CHF
  Assets:Account           1 EUR
  Assets:Account           1 AUD
  Assets:Other
"#,
            Booking::Strict,
            BookingError::Transaction(TransactionBookingError::AutoPostMultipleBuckets(
                ["USD", "CHF", "EUR", "AUD"].map(String::from).to_vec(),
            )),
        );
    }
}

#[test]
fn test_order__groups_of_auto_postings() {
    for _ in 0..ORDER_RUNS {
        booking_test_err(
            r#"
2016-05-02 * #apply
  Assets:Account             {USD}
  Assets:Other               {2.00 EUR}
"#,
            Booking::Strict,
            BookingError::Posting(0, PostingBookingError::CannotInferAnything),
        );
        booking_test_err(
            r#"
2016-05-02 * #apply
  Assets:Other               {2.00 EUR}
  Assets:Account             {USD}
"#,
            Booking::Strict,
            BookingError::Posting(0, PostingBookingError::CannotInferCurrency),
        );
    }
}

// Lots which the method ranks equal are taken in the order they were added, whatever their cost.
#[test]
fn test_reduce__tied_lots__fifo_takes_the_first_added() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {3.00 USD}
  Assets:Account           1 HOOL {2.00 USD}

2016-05-02 * #apply
  Assets:Account          -1 HOOL {}

2016-05-02 * #booked
  Assets:Account          -1 HOOL {3.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account           1 HOOL {2.00 USD, 2016-01-01}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__tied_lots__lifo_does_not_reverse_one_date() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {2.00 USD}
  Assets:Account           1 HOOL {3.00 USD}
  Assets:Account           1 HOOL {1.00 USD}

2016-05-02 * #apply
  Assets:Account          -1 HOOL {}

2016-05-02 * #booked
  Assets:Account          -1 HOOL {2.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account           1 HOOL {3.00 USD, 2016-01-01}
  Assets:Account           1 HOOL {1.00 USD, 2016-01-01}
"#,
        Booking::Lifo,
    );
}

#[test]
fn test_reduce__tied_lots__hifo_ignores_date_and_label() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {3.00 USD, 2016-01-01, "z"}
  Assets:Account           1 HOOL {3.00 USD, 2015-01-01, "a"}

2016-05-02 * #apply
  Assets:Account          -1 HOOL {}

2016-05-02 * #booked
  Assets:Account          -1 HOOL {3.00 USD, 2016-01-01, "z"}

2016-01-01 * #ex
  Assets:Account           1 HOOL {3.00 USD, 2015-01-01, "a"}
"#,
        Booking::Hifo,
    );
}

#[test]
fn test_reduce__tied_lots__strict_with_size_takes_the_first_added() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           2 HOOL {3.00 USD}
  Assets:Account           2 HOOL {2.00 USD}
  Assets:Account           1 HOOL {1.00 USD}

2016-05-02 * #apply
  Assets:Account          -2 HOOL {}

2016-05-02 * #booked
  Assets:Account          -2 HOOL {3.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account           2 HOOL {2.00 USD, 2016-01-01}
  Assets:Account           1 HOOL {1.00 USD, 2016-01-01}
"#,
        Booking::StrictWithSize,
    );
}

#[test]
fn test_augment__a_held_lot_keeps_its_place_and_a_sold_out_one_goes_last() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {3.00 USD}
  Assets:Account           1 HOOL {2.00 USD}
  Assets:Account           1 HOOL {1.00 USD}

2016-01-01 * #apply-combined
  Assets:Account           1 HOOL {3.00 USD}
  Assets:Account          -1 HOOL {2.00 USD}

2016-01-01 * #apply-combined
  Assets:Account           1 HOOL {2.00 USD}

2016-01-01 * #apply-combined
  Assets:Account          -3 HOOL {}

2016-01-01 * #ex
  Assets:Account           1 HOOL {2.00 USD, 2016-01-01}
"#,
        Booking::Fifo,
    );
}

#[test]
fn test_reduce__selling_all__lists_lots_in_the_order_the_method_takes_them() {
    let source = r#"
2016-01-01 * #ante
  Assets:Account           1 HOOL {3.00 USD, 2016-01-02}
  Assets:Account           1 HOOL {2.00 USD, 2016-01-01}
  Assets:Account           1 HOOL {4.00 USD, 2016-01-02}

2016-05-02 * #apply
  Assets:Account          -3 HOOL {}
"#;
    let three = "-1 {3.00 USD, 2016-01-02}";
    let two = "-1 {2.00 USD, 2016-01-01}";
    let four = "-1 {4.00 USD, 2016-01-02}";
    for (method, expected) in [
        (Booking::Strict, [three, two, four]),
        (Booking::StrictWithSize, [three, two, four]),
        (Booking::Fifo, [two, three, four]),
        (Booking::Lifo, [three, four, two]),
        (Booking::Hifo, [four, three, two]),
    ] {
        assert_eq!(booked_lots(source, method), expected, "{method}");
    }
}

// A cost which names no currency matches only lots whose cost is in the currency the posting
// balances in.
#[test]
fn test_reduce__unnamed_cost_currency__matches_lots_of_the_currency_group() {
    for (method, ante, apply, ex) in [
        (
            Booking::Strict,
            ["10 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
            ["-4 HOOL {}", "4 EUR"],
            ["6 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
        ),
        (
            Booking::Strict,
            ["10 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
            ["-10 HOOL {2016-01-01}", "10 EUR"],
            ["10 HOOL {2.00 USD}", "4 EUR"],
        ),
        (
            Booking::Lifo,
            ["10 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
            ["-4 HOOL {}", "8 USD"],
            ["10 HOOL {1.00 EUR}", "6 HOOL {2.00 USD}"],
        ),
        (
            Booking::Fifo,
            ["-10 HOOL {1.00 EUR}", "-10 HOOL {2.00 USD}"],
            ["4 HOOL {}", "-4 EUR"],
            ["-6 HOOL {1.00 EUR}", "-10 HOOL {2.00 USD}"],
        ),
        (
            Booking::Strict,
            ["5 HOOL {1.00 EUR, \"x\"}", "5 HOOL {2.00 USD, \"x\"}"],
            ["-4 HOOL {\"x\"}", "8 USD"],
            ["5 HOOL {1.00 EUR, \"x\"}", "1 HOOL {2.00 USD, \"x\"}"],
        ),
        (
            Booking::Strict,
            ["10 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
            ["-4 HOOL {} @ 3.00 EUR", "12 EUR"],
            ["6 HOOL {1.00 EUR}", "10 HOOL {2.00 USD}"],
        ),
    ] {
        let [first, second] = ante;
        let [sale, cash] = apply;
        // the cash posted by the apply transaction is not in the account
        let ex = ex
            .iter()
            .filter(|posting| posting.contains("HOOL"))
            .map(|posting| format!("  Assets:Account          {posting}\n"))
            .collect::<String>();
        booking_test_ok(
            &format!(
                r#"
2016-01-01 * #ante
  Assets:Account          {first}
  Assets:Account          {second}

2016-05-02 * #apply
  Assets:Account          {sale}
  Assets:Cash             {cash}

2016-01-01 * #ex
{ex}  Assets:Cash             {cash}
"#
            ),
            method,
        );
    }
}

#[test]
fn test_reduce__unnamed_cost_currency__no_lot_in_the_currency_group() {
    for (method, sale, cash, err) in [
        (
            Booking::Strict,
            "-14 HOOL {}",
            "14 EUR",
            PostingBookingError::NotEnoughLotsToReduce,
        ),
        (
            Booking::Strict,
            "-4 HOOL {} @ 3.00 GBP",
            "12 GBP",
            PostingBookingError::NoPositionMatches,
        ),
        (
            Booking::Strict,
            "-4 HOOL {2016-01-01} @ 3.00 GBP",
            "12 GBP",
            PostingBookingError::NoPositionMatches,
        ),
        (
            Booking::Fifo,
            "-4 HOOL {}",
            "4 GBP",
            PostingBookingError::NoPositionMatches,
        ),
    ] {
        booking_test_err(
            &format!(
                r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {{1.00 EUR}}
  Assets:Account          10 HOOL {{2.00 USD}}

2016-05-02 * #apply
  Assets:Account          {sale}
  Assets:Cash             {cash}
"#
            ),
            method,
            BookingError::Posting(0, err),
        );
    }
}

// The purchase is booked first and adds a lot of the same date in another currency.
#[test]
fn test_reduce__unnamed_cost_currency__beside_a_purchase_in_another() {
    for _ in 0..ORDER_RUNS {
        booking_test_ok(
            r#"
2016-01-01 * #ante
  Assets:Account           8 HOOL {1.00 EUR}
  Assets:Account           5 HOOL {2.00 EUR}

2016-01-01 * #apply
  Assets:Account           3 HOOL {1.25 USD}
  Assets:Account         -13 HOOL {2016-01-01} @ 9.00 EUR
  Assets:Cash             18 EUR
  Assets:Cash          -3.75 USD

2016-01-01 * #ex
  Assets:Account           3 HOOL {1.25 USD}
  Assets:Cash             18 EUR
  Assets:Cash          -3.75 USD
"#,
            Booking::Strict,
        );
    }
}

// Nothing says which currency the cost is in, so the group is the commodity's own.
#[test]
fn test_reduce__unnamed_cost_currency__nothing_to_balance_in() {
    booking_test_err(
        r#"
2016-01-01 * #ante
  Assets:Account          10 HOOL {1.00 EUR}
  Assets:Account          10 HOOL {2.00 USD}

2016-05-02 * #apply
  Assets:Account          -4 HOOL {}
  Assets:Cash
"#,
        Booking::Strict,
        BookingError::Posting(0, PostingBookingError::MultipleCostCurrenciesMatch),
    );
}

// Selling everything means exactly everything, however many places the units are written with.
#[test]
fn test_reduce__close_to_everything__fifo_sells_only_what_is_asked() {
    booking_test_ok(
        r#"
2016-01-01 * #ante
  Assets:Account        1.01 HOOL {1.00 USD}
  Assets:Account        1.02 HOOL {2.00 USD}

2016-05-02 * #apply
  Assets:Account        -2.0 HOOL {}

2016-05-02 * #booked
  Assets:Account       -1.01 HOOL {1.00 USD, 2016-01-01}
  Assets:Account       -0.99 HOOL {2.00 USD, 2016-01-01}

2016-01-01 * #ex
  Assets:Account        0.03 HOOL {2.00 USD, 2016-01-01}
"#,
        Booking::Fifo,
    );
}

// Which postings reduce is told by matching, not by adding up units: an account can hold lots
// of both signs, and each posting then reduces the ones opposite to it.
#[test]
fn test_find_reductions__lots_of_both_signs() {
    let source = r#"
2016-01-01 * #ante
  Assets:Account        10 HOOL {2.00 USD}
  Assets:Account        -1 HOOL {3.00 USD, "s"}

2016-05-02 * #apply
  Assets:Account         2 HOOL {2.00 USD}
  Assets:Account         1 HOOL {"s"}
  Assets:Cash           -7 USD
"#;
    let (found, booked) = reducing(source, Booking::Strict);
    // the first is matched with the long lot it names, and the second still finds the short one
    assert_eq!(found, Ok(vec![true, true, false]));
    assert_eq!(booked, found);
}

#[test]
fn test_find_reductions__what_only_balancing_gives_is_left_out() {
    let source = r#"
2016-01-01 * #ante
  Assets:Account         5 HOOL {2.00 USD}

2016-05-02 * #apply
  Assets:Account        -5 HOOL {}
  Assets:Other           1 HOOL {USD}
  Assets:Account        -2 HOOL {}
  Assets:Cash
"#;
    let (found, booked) = reducing(source, Booking::Fifo);
    assert_eq!(found, Ok(vec![true, false, false, false]));
    assert_eq!(
        booked,
        Err(BookingError::Transaction(
            TransactionBookingError::TooManyMissingNumbers
        ))
    );
}

#[test]
fn test_find_reductions__the_lots_refuse() {
    let source = r#"
2016-01-01 * #ante
  Assets:Account         5 HOOL {2.00 USD}

2016-05-02 * #apply
  Assets:Other           1 HOOL {USD}
  Assets:Account        -9 HOOL {}
  Assets:Cash
"#;
    let (found, _) = reducing(source, Booking::Fifo);
    assert_eq!(
        found,
        Err(BookingError::Posting(
            1,
            PostingBookingError::NotEnoughLotsToReduce
        ))
    );
}

// A lot bought and sold out again is gone, as is a lot at a cost of no units.
#[test]
fn test_augment__lots_which_cancel_are_dropped() {
    for method in [Booking::Strict, Booking::Fifo, Booking::None] {
        booking_test_ok(
            r#"
2016-05-02 * #apply
  Assets:Account         0 HOOL {1.00 USD}

2016-01-01 * #ex
"#,
            method,
        );
    }
    for method in [Booking::Strict, Booking::Fifo] {
        booking_test_ok(
            r#"
2016-05-02 * #apply
  Assets:Account         5 HOOL {1.00 USD}
  Assets:Account        -5 HOOL {1.00 USD}

2016-01-01 * #ex
"#,
            method,
        );
    }
}

#[test]
fn test_reduce__close_to_everything__strict_is_ambiguous() {
    for (first, second) in [("1.01", "1.02"), ("1.0", "1.01")] {
        booking_test_err(
            &format!(
                r#"
2016-01-01 * #ante
  Assets:Account        {first} HOOL {{1.00 USD}}
  Assets:Account        {second} HOOL {{2.00 USD}}

2016-05-02 * #apply
  Assets:Account        -2.0 HOOL {{}}
"#
            ),
            Booking::Strict,
            BookingError::Posting(0, PostingBookingError::AmbiguousMatches),
        );
    }
}
