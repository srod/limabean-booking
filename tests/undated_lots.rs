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
