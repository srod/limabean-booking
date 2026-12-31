#![cfg(feature = "lima-parser-types")]

use beancount_parser_lima::{BeancountParser, BeancountSources, DirectiveVariant, ParseSuccess};
use limabean_booking::{Booking, BookingError, Cost, LimaTolerance, PostingBookingError, book};
use rust_decimal::Decimal;
use std::collections::HashMap;

type CostRow = (Decimal, String);

fn book_journal(source: &str, method: Booking) -> Vec<Result<Vec<CostRow>, BookingError>> {
    let sources = BeancountSources::from(source);
    let parser = BeancountParser::new(&sources);
    let ParseSuccess {
        directives,
        options,
        ..
    } = parser.parse().unwrap();
    let tolerance = LimaTolerance::from(&options);
    let mut inventory = HashMap::new();

    directives
        .iter()
        .filter_map(|directive| {
            let DirectiveVariant::Transaction(transaction) = directive.variant() else {
                return None;
            };
            let postings: Vec<_> = transaction.postings().collect();
            Some(
                book(
                    *directive.date().item(),
                    &postings,
                    &tolerance,
                    |account| inventory.get(&account),
                    |_| method,
                )
                .map(|booked| {
                    inventory.extend(booked.updated_inventory);
                    booked
                        .interpolated_postings
                        .into_iter()
                        .filter_map(|posting| posting.cost)
                        .flat_map(|costs| {
                            costs.into_currency_costs().map(|(currency, cost)| {
                                (cost.units, Cost::from((&currency, &cost)).to_string())
                            })
                        })
                        .collect()
                }),
            )
        })
        .collect()
}

#[test]
fn a_lot_with_inferred_units_and_its_reduction_have_no_date() {
    let booked = book_journal(
        r#"
2027-03-04 * "Acquire copper"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-03-06 * "Sell some copper"
  Assets:Metal -1 CUP {7 CAD}
  Assets:Bank 7 CAD
"#,
        Booking::Strict,
    );
    assert_eq!(booked[0], Ok(vec![(Decimal::from(4), "{7 CAD}".into())]));
    assert_eq!(booked[1], Ok(vec![(Decimal::from(-1), "{7 CAD}".into())]));
}

#[test]
fn a_date_selector_only_matches_dated_lots_at_the_same_cost() {
    let booked = book_journal(
        r#"
2027-03-11 * "Acquire copper by value"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-03-12 * "Acquire more copper by value"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -14 CAD
2027-03-13 * "Acquire copper by quantity"
  Assets:Metal 3 CUP {7 CAD}
  Assets:Bank -21 CAD
2027-03-14 * "Acquire copper with an explicit lot date"
  Assets:Metal CUP {7 CAD, 2027-03-07}
  Assets:Bank -14 CAD
2027-03-15 * "No lot has this date"
  Assets:Metal -1 CUP {2027-03-11}
  Assets:Bank 7 CAD
2027-03-16 * "Sell the default-dated lot"
  Assets:Metal -3 CUP {2027-03-13}
  Assets:Bank 21 CAD
2027-03-17 * "Sell the explicitly dated lot"
  Assets:Metal -2 CUP {2027-03-07}
  Assets:Bank 14 CAD
2027-03-18 * "Sell from the accumulated undated lot"
  Assets:Metal -5 CUP {}
  Assets:Bank 35 CAD
"#,
        Booking::Strict,
    );
    assert_eq!(
        booked[4],
        Err(BookingError::Posting(
            0,
            PostingBookingError::NoPositionMatches
        ))
    );
    for (index, units, cost) in [
        (5, -3, "{2027-03-13, 7 CAD}"),
        (6, -2, "{2027-03-07, 7 CAD}"),
        (7, -5, "{7 CAD}"),
    ] {
        assert_eq!(booked[index], Ok(vec![(Decimal::from(units), cost.into())]));
    }
}

#[test]
fn fifo_and_lifo_require_dates_before_filtering_by_sign_or_checking_quantity() {
    for method in [Booking::Fifo, Booking::Lifo] {
        let booked = book_journal(
            r#"
2027-04-04 * "Acquire copper by value"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-04-05 * "Infer a short lot"
  Assets:Metal CUP {5 CAD}
  Assets:Bank 15 CAD
2027-04-06 * "Ambiguous, including after a prior reduction"
  Assets:Metal -2 CUP {7 CAD}
  Assets:Metal -1 CUP {}
  Assets:Bank 21 CAD
2027-04-07 * "Ambiguous even when undersupplied"
  Assets:Metal -9 CUP {}
  Assets:Bank CAD
2027-04-08 * "The prior reductions did not change inventory"
  Assets:Metal -4 CUP {7 CAD}
  Assets:Bank 28 CAD
2027-04-09 * "Cover the sole remaining lot"
  Assets:Metal 3 CUP {}
  Assets:Bank -15 CAD
"#,
            method,
        );
        assert_eq!(
            booked[2],
            Err(BookingError::Posting(
                1,
                PostingBookingError::AmbiguousMatches
            )),
            "{method}"
        );
        assert_eq!(
            booked[3],
            Err(BookingError::Posting(
                0,
                PostingBookingError::AmbiguousMatches
            )),
            "{method}"
        );
        assert_eq!(booked[4], Ok(vec![(Decimal::from(-4), "{7 CAD}".into())]));
        assert_eq!(booked[5], Ok(vec![(Decimal::from(3), "{5 CAD}".into())]));
    }
}

#[test]
fn strict_with_size_requires_dates_only_to_break_exact_size_ties() {
    let booked = book_journal(
        r#"
2027-05-04 * "Acquire copper by value"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-05-05 * "Acquire copper by quantity"
  Assets:Metal 4 CUP {5 CAD}
  Assets:Bank -20 CAD
2027-05-06 * "Neither exact-size lot can be ordered first"
  Assets:Metal -4 CUP {}
  Assets:Bank CAD
2027-05-07 * "A full sale does not order by date"
  Assets:Metal -8 CUP {}
  Assets:Bank 48 CAD
2027-05-08 * "Acquire copper by value again"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-05-09 * "Acquire copper in another lot size"
  Assets:Metal 3 CUP {5 CAD}
  Assets:Bank -15 CAD
2027-05-10 * "Only the undated lot matches the size"
  Assets:Metal -4 CUP {}
  Assets:Bank 28 CAD
"#,
        Booking::StrictWithSize,
    );
    assert_eq!(
        booked[2],
        Err(BookingError::Posting(
            0,
            PostingBookingError::AmbiguousMatches
        ))
    );
    assert_eq!(
        booked[3],
        Ok(vec![
            (Decimal::from(-4), "{7 CAD}".into()),
            (Decimal::from(-4), "{2027-05-05, 5 CAD}".into()),
        ])
    );
    assert_eq!(booked[6], Ok(vec![(Decimal::from(-4), "{7 CAD}".into())]));
}

#[test]
fn a_full_sale_needs_dates_for_fifo_and_lifo_but_not_hifo() {
    let source = r#"
2027-06-04 * "Acquire copper by value"
  Assets:Metal CUP {7 CAD}
  Assets:Bank -28 CAD
2027-06-05 * "Acquire more expensive copper"
  Assets:Metal 2 CUP {9 CAD}
  Assets:Bank -18 CAD
2027-06-06 * "Sell all the copper"
  Assets:Metal -6 CUP {}
  Assets:Bank 46 CAD
"#;
    for method in [Booking::Fifo, Booking::Lifo] {
        assert_eq!(
            book_journal(source, method)[2],
            Err(BookingError::Posting(
                0,
                PostingBookingError::AmbiguousMatches
            )),
            "{method}"
        );
    }
    assert_eq!(
        book_journal(source, Booking::Hifo)[2],
        Ok(vec![
            (Decimal::from(-2), "{2027-06-05, 9 CAD}".into()),
            (Decimal::from(-4), "{7 CAD}".into()),
        ])
    );
}

#[test]
fn full_sale_at_the_precision_limit_depends_on_booking_method() {
    let source = r#"
2027-07-04 * "Acquire two lots"
  Assets:Metal 5.0000000000000000000000000001 CUP {1 CAD, "first"}
  Assets:Metal 4 CUP {1 CAD, "second"}
  Assets:Bank CAD
2027-07-05 * "Sell the rounded total"
  Assets:Metal -9 CUP {CAD}
  Assets:Bank CAD
2027-07-06 * "Sell any remainder of the second lot"
  Assets:Metal -0.0000000000000000000000000001 CUP {"second"}
  Assets:Bank CAD
"#;
    let first = "{2027-07-04, 1 CAD, \"first\"}";
    let second = "{2027-07-04, 1 CAD, \"second\"}";
    let first_units = "-5.0000000000000000000000000001"
        .parse::<Decimal>()
        .unwrap();
    for method in [Booking::Strict, Booking::StrictWithSize] {
        let booked = book_journal(source, method);
        assert!(booked[0].is_ok(), "{method}: {:?}", booked[0]);
        assert_eq!(
            booked[1],
            Ok(vec![
                (first_units, first.into()),
                (Decimal::from(-4), second.into())
            ]),
            "{method}"
        );
    }
    let last_units = "-3.9999999999999999999999999999"
        .parse::<Decimal>()
        .unwrap();
    for method in [Booking::Fifo, Booking::Lifo, Booking::Hifo] {
        let booked = book_journal(source, method);
        assert_eq!(
            booked[1],
            Ok(vec![
                (first_units, first.into()),
                (last_units, second.into())
            ]),
            "{method}"
        );
        assert_eq!(
            booked[2],
            Ok(vec![(Decimal::new(-1, 28), second.into())]),
            "{method}"
        );
    }
}
