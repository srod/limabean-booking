#![allow(clippy::type_complexity)]
use beancount_parser_lima::{self as parser, DirectiveVariant};
use hashbrown::HashMap;
use rust_decimal::Decimal;
use std::{borrow::Cow, collections::HashSet, io::stderr, iter::once};
use time::Date;
use tracing_subscriber::EnvFilter;

use crate::{
    Booking, BookingError, Bookings, Cost, Interpolated, Inventory, LimaParserBookingTypes,
    LimaTolerance, Position, Positions, Tolerance, book::BookingsAndResiduals, book_with_residuals,
    is_supported_method,
};

const ANTE_TAG: &str = "ante";
const EX_TAG: &str = "ex";
const APPLY_TAG: &str = "apply";
const APPLY_COMBINED_TAG: &str = "apply-combined";
const MUST_BALANCE_TAG: &str = "bal";
const BOOKED_TAG: &str = "booked";
// unused:
// const AMBI_MATCHES_TAG: &str = "ambi-matches";
// const AMBI_RESOLVED_TAG: &str = "ambi-resolved";
// const REDUCED_TAG: &str = "reduced";
// const PRINT_TAG: &str = "print";

pub(crate) fn booking_test_ok(source: &str, method: Booking) {
    booking_test(source, method, None);
}

pub(crate) fn booking_test_err(source: &str, method: Booking, err: BookingError) {
    booking_test(source, method, Some(err));
}

fn booking_test(source: &str, method: Booking, expected_err: Option<BookingError>) {
    let sources = parser::BeancountSources::from(source);
    let parser = parser::BeancountParser::new(&sources);
    let error_w = &mut stderr();

    if !is_supported_method(method) {
        panic!("Failing for now because Booking::{method} is unsupported");
    }

    match parser.parse() {
        Err(parser::ParseError { errors, .. }) => {
            sources.write_errors_or_warnings(error_w, errors).unwrap();
            panic!("unexpected parse failure in test data");
        }

        Ok(parser::ParseSuccess {
            directives,
            options,
            ..
        }) => {
            let tolerance: LimaTolerance = (&options).into();
            let mut ante_inventory = Inventory::default();

            if let Some((date, ante_postings, _)) = get_postings(&directives, ANTE_TAG).next() {
                let BookingsAndResiduals {
                    bookings:
                        Bookings {
                            updated_inventory, ..
                        },
                    ..
                } = book_with_residuals(date, &ante_postings, &tolerance, |_| None, |_| method)
                    .unwrap();

                ante_inventory = updated_inventory;
            }

            init_tracing();

            // run a separate test for each posting tagged with apply
            for (i_apply, (date, postings, apply_string, must_balance)) in
                get_postings_and_whether_tagged(&directives, APPLY_TAG, Some(MUST_BALANCE_TAG))
                    .enumerate()
            {
                let mut actual_inventory = ante_inventory.clone().into();

                let location = format!("{} {}", ordinal(i_apply), APPLY_TAG);
                if let Some(Bookings {
                    interpolated_postings,
                    updated_inventory,
                    ..
                }) = book_and_check_error(
                    date,
                    &postings,
                    &mut actual_inventory,
                    &tolerance,
                    method,
                    must_balance,
                    expected_err.as_ref(),
                    &location,
                    &apply_string,
                ) {
                    for (acc, positions) in updated_inventory {
                        actual_inventory.insert(acc, positions);
                    }

                    check_inventory_as_expected(actual_inventory, &directives, &tolerance, method);

                    check_postings_as_expected(interpolated_postings, &directives);
                }
            }

            // run a single tests for all combined, if any
            let apply_combined = get_postings_and_whether_tagged(
                &directives,
                APPLY_COMBINED_TAG,
                Some(MUST_BALANCE_TAG),
            )
            .enumerate()
            .collect::<Vec<_>>();
            if !apply_combined.is_empty() {
                let mut actual_inventory = ante_inventory.clone().into();
                let mut actual_postings = Vec::default();

                for (i_apply, (date, postings, apply_string, must_balance)) in apply_combined {
                    let location = format!("{} {}", ordinal(i_apply), APPLY_TAG);
                    if let Some(Bookings {
                        interpolated_postings,
                        updated_inventory,
                        ..
                    }) = book_and_check_error(
                        date,
                        &postings,
                        &mut actual_inventory,
                        &tolerance,
                        method,
                        must_balance,
                        expected_err.as_ref(),
                        &location,
                        &apply_string,
                    ) {
                        for (acc, positions) in updated_inventory {
                            actual_inventory.insert(acc, positions);
                        }

                        actual_postings.extend(interpolated_postings);
                    }
                }

                check_inventory_as_expected(actual_inventory, &directives, &tolerance, method);

                check_postings_as_expected(actual_postings, &directives);
            }
        }
    }
}

/// Which postings of the `#apply` transaction after the `#ante` one booking says reduce.
pub(crate) fn reducing(source: &str, method: Booking) -> Result<Vec<bool>, BookingError> {
    let sources = parser::BeancountSources::from(source);
    let parser = parser::BeancountParser::new(&sources);
    let parser::ParseSuccess {
        directives,
        options,
        ..
    } = parser
        .parse()
        .unwrap_or_else(|_| panic!("unexpected parse failure in test data"));
    let tolerance: LimaTolerance = (&options).into();

    let (date, ante, _) = get_postings(&directives, ANTE_TAG)
        .next()
        .expect("missing ante tag in test data");
    let inventory = book_with_residuals(date, &ante, &tolerance, |_| None, |_| method)
        .unwrap()
        .bookings
        .updated_inventory;
    let (date, apply, _) = get_postings(&directives, APPLY_TAG)
        .next()
        .expect("missing apply tag in test data");
    let lookup = |account| inventory.get(&account);
    book_with_residuals(date, &apply, &tolerance, lookup, |_| method).map(|booked| booked.reducing)
}

/// The lots the `#apply` transaction books after the `#ante` one, in the order it lists them,
/// which the set comparison of `#booked` does not see.
pub(crate) fn booked_lots(source: &str, method: Booking) -> Vec<String> {
    let sources = parser::BeancountSources::from(source);
    let parser = parser::BeancountParser::new(&sources);
    let parser::ParseSuccess {
        directives,
        options,
        ..
    } = parser
        .parse()
        .unwrap_or_else(|_| panic!("unexpected parse failure in test data"));
    let tolerance: LimaTolerance = (&options).into();

    let (date, ante, _) = get_postings(&directives, ANTE_TAG)
        .next()
        .expect("missing ante tag in test data");
    let inventory = book_with_residuals(date, &ante, &tolerance, |_| None, |_| method)
        .unwrap()
        .bookings
        .updated_inventory;
    let (date, apply, _) = get_postings(&directives, APPLY_TAG)
        .next()
        .expect("missing apply tag in test data");
    book_with_residuals(
        date,
        &apply,
        &tolerance,
        |account| inventory.get(&account),
        |_| method,
    )
    .unwrap()
    .bookings
    .interpolated_postings
    .into_iter()
    .filter_map(|posting| posting.cost)
    .flat_map(|costs| {
        costs
            .into_currency_costs()
            .map(|(currency, cost)| {
                let date = cost
                    .date
                    .map_or_else(String::new, |date| format!(", {date}"));
                format!("{} {{{} {currency}{date}}}", cost.units, cost.per_unit)
            })
            .collect::<Vec<_>>()
    })
    .collect()
}

fn ordinal(i: usize) -> String {
    format!(
        "{}{}",
        i,
        match i {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    )
}

// it's only a test, bah!
#[allow(clippy::too_many_arguments)]
fn book_and_check_error<'a, 'p, T>(
    date: Date,
    postings: &[&'a parser::Spanned<parser::Posting<'a>>],
    inventory: &mut Inventory<LimaParserBookingTypes<'a>>,
    tolerance: &T,
    method: Booking,
    must_balance: bool,
    expected_err: Option<&BookingError>,
    location_in_case_of_error: &str,
    source_in_case_of_error: &str,
) -> Option<Bookings<'p, LimaParserBookingTypes<'a>, parser::Spanned<parser::Posting<'a>>>>
where
    T: Tolerance<Types = LimaParserBookingTypes<'a>>,
{
    match (
        book_with_residuals(
            date,
            postings,
            tolerance,
            |accname| inventory.get(accname),
            |_| method,
        ),
        expected_err,
    ) {
        (
            Ok(BookingsAndResiduals {
                bookings,
                residuals,
                ..
            }),
            None,
        ) => {
            if must_balance && !residuals.is_empty() {
                panic!("unbalanced transaction, residual {:?}", &residuals);
            } else {
                Some(bookings)
            }
        }
        (Err(e), Some(expected_err)) => {
            assert_eq!(&e, expected_err);
            None
        }
        (Ok(_), Some(_)) => {
            panic!("unexpected success at {location_in_case_of_error}\n{source_in_case_of_error}")
        }
        (Err(e), None) => panic!(
            "unexpected failure {e} at {location_in_case_of_error}\n{source_in_case_of_error}"
        ),
    }
}

fn check_inventory_as_expected<'a, 'p, T>(
    actual_inventory: Inventory<LimaParserBookingTypes<'a>>,
    directives: &'p [parser::Spanned<parser::Directive<'a>>],
    tolerance: &T,
    method: Booking,
) where
    T: Tolerance<Types = LimaParserBookingTypes<'a>>,
{
    let (date, postings, _) = get_postings(directives, EX_TAG)
        .next()
        .expect("missing ex tag in test data");
    let BookingsAndResiduals {
        bookings:
            Bookings {
                updated_inventory: expected_inventory,
                ..
            },
        ..
    } = book_with_residuals(date, &postings, tolerance, |_| None, |_| method).unwrap();

    // an account with nothing left is the same as one never held: remove all such before comparison
    let held = |inventory: Inventory<_>| {
        Into::<Inventory<_>>::into(
            inventory
                .into_iter()
                .filter_map(|(account, positions)| {
                    (!positions.is_empty()).then_some((account, positions))
                })
                .collect::<HashMap<_, _>>(),
        )
    };

    assert_eq!(&held(actual_inventory), &held(expected_inventory));
}

fn check_postings_as_expected<'a, 'p>(
    actual_postings: Vec<
        Interpolated<LimaParserBookingTypes<'a>, parser::Spanned<parser::Posting<'a>>>,
    >,
    directives: &'p [parser::Spanned<parser::Directive<'a>>],
) where
    'a: 'p,
{
    if let Some((_date, expected_postings, _)) = get_postings(directives, BOOKED_TAG).next() {
        let actual = actual_postings
            .into_iter()
            .flat_map(|actual_posting| {
                let Interpolated {
                    posting: actual_posting,
                    units: actual_units,
                    currency: actual_currency,
                    cost: actual_cost,
                    price: _actual_price, // TODO price comparison
                    ..
                } = actual_posting;
                let actual_account = actual_posting.account().item().as_ref();
                if let Some(actual_cost) = actual_cost {
                    actual_cost
                        .into_currency_costs()
                        .filter_map(|(cur, pc)| {
                            // we filter out zero postings, since they're generally not included in the expected
                            (pc.units != Decimal::ZERO).then_some((
                                actual_account,
                                pc.units,
                                actual_currency,
                                Some(pc.per_unit),
                                Some(cur),
                                pc.date,
                                pc.label,
                                pc.merge,
                            ))
                        })
                        .collect::<HashSet<_>>()
                } else if actual_units != Decimal::ZERO {
                    once((
                        actual_account,
                        actual_units,
                        actual_currency,
                        None,
                        None,
                        None,
                        None,
                        false,
                    ))
                    .collect::<HashSet<_>>()
                } else {
                    HashSet::default()
                }
            })
            .collect::<HashSet<_>>();

        let expected = expected_postings
            .into_iter()
            .map(|spanned| {
                let posting = spanned.item();
                let expected_account = posting.account().item().as_ref();
                if let Some(cost) = posting.cost_spec() {
                    let per_unit = cost.per_unit().map(|x| x.item().value());
                    let currency = cost.currency().map(|x| x.item().into());
                    let date = cost.date().map(|x| x.item());
                    let label = cost.label().map(|x| Cow::Borrowed(*x.item()));
                    let merge = cost.merge();
                    (
                        expected_account,
                        posting.amount().unwrap().item().value(),
                        posting.currency().unwrap().item().into(),
                        per_unit,
                        currency,
                        date.copied(),
                        label,
                        merge,
                    )
                } else {
                    (
                        expected_account,
                        posting.amount().unwrap().item().value(),
                        posting.currency().unwrap().item().into(),
                        None,
                        None,
                        None,
                        None,
                        false,
                    )
                }
            })
            .collect::<HashSet<_>>();

        assert_eq!(actual, expected);
    }
}

fn get_postings<'a, 'p>(
    directives: &'p [parser::Spanned<parser::Directive<'a>>],
    tag0: &'static str,
) -> impl Iterator<Item = (Date, Vec<&'p parser::Spanned<parser::Posting<'a>>>, String)>
where
    'a: 'p,
{
    get_postings_and_whether_tagged(directives, tag0, None)
        .map(|(date, postings, description, _is_tagged)| (date, postings, description))
}

fn get_postings_and_whether_tagged<'a, 'p>(
    directives: &'p [parser::Spanned<parser::Directive<'a>>],
    tag0: &'static str,
    tag1: Option<&'static str>,
) -> impl Iterator<
    Item = (
        Date,
        Vec<&'p parser::Spanned<parser::Posting<'a>>>,
        String,
        bool,
    ),
>
where
    'a: 'p,
{
    directives
        .iter()
        .filter(move |d| d.metadata().tags().any(|tag| tag.item().as_ref() == tag0))
        .filter_map(move |d| {
            if let parser::DirectiveVariant::Transaction(t) = d.variant() {
                Some((
                    *d.date().item(),
                    t.postings().collect::<Vec<_>>(),
                    d.to_string(),
                    tag1.is_some_and(|tag1| {
                        d.metadata().tags().any(|tag| tag.item().as_ref() == tag1)
                    }),
                ))
            } else {
                None
            }
        })
}

pub(crate) fn positions_test(
    source: &str,
    method: Booking,
    expected_positions: &[(
        &str,
        Decimal,
        Option<(time::Date, Decimal, &str, Option<&str>, bool)>,
    )],
) {
    let sources = parser::BeancountSources::from(source);
    let parser = parser::BeancountParser::new(&sources);
    let error_w = &mut stderr();

    if !is_supported_method(method) {
        panic!("Failing for now because Booking::{method} is unsupported");
    }

    match parser.parse() {
        Err(parser::ParseError { errors, .. }) => {
            sources.write_errors_or_warnings(error_w, errors).unwrap();
            panic!("unexpected parse failure in test data");
        }

        Ok(parser::ParseSuccess { directives, .. }) => {
            if directives.len() != 1 {
                panic!("test requires precisely 1 directive");
            }
            let directive = directives[0].item();

            if let DirectiveVariant::Transaction(txn) = directive.variant() {
                let positions = txn
                    .postings()
                    .map(|p| {
                        let amount = p.amount().expect("posting amount is required");
                        let units = amount.value();
                        let currency = p.currency().expect("posting currency is required").item();

                        if let Some(cost_spec) = p.cost_spec().as_ref().map(|cs| cs.item()) {
                            let cost_per_unit = cost_spec
                                .per_unit()
                                .expect("cost per-unit is required")
                                .value();
                            let cost_currency = cost_spec
                                .currency()
                                .expect("cost currency is required")
                                .item();
                            let cost_date =
                                *cost_spec.date().expect("cost date is required").item();
                            let cost_label =
                                cost_spec.label().map(|label| Cow::Borrowed(*label.item()));
                            let merge = cost_spec.merge();
                            let cost = Cost {
                                date: Some(cost_date),
                                per_unit: cost_per_unit,
                                total: Decimal::ZERO, // doesn't matter for this test
                                currency: cost_currency.into(),
                                label: cost_label,
                                merge,
                            };

                            Position {
                                currency: currency.into(),
                                units,
                                cost: Some(cost),
                            }
                        } else {
                            Position {
                                currency: currency.into(),
                                units,
                                cost: None,
                            }
                        }
                    })
                    .collect::<Vec<_>>();

                init_tracing();

                let mut actual_positions = Positions::<LimaParserBookingTypes>::default();
                for Position {
                    currency,
                    units,
                    cost,
                } in positions
                {
                    actual_positions
                        .accumulate(units, currency, cost, method)
                        .unwrap();
                }

                let actual_positions = actual_positions
                    .iter()
                    .map(|p| {
                        (
                            p.currency,
                            p.units,
                            p.cost.as_ref().map(|cost| {
                                (
                                    cost.date,
                                    cost.per_unit,
                                    cost.currency,
                                    cost.label.as_ref().map(|label| label.as_ref()),
                                    cost.merge,
                                )
                            }),
                        )
                    })
                    .collect::<Vec<_>>();
                let expected_positions: Vec<_> = expected_positions
                    .iter()
                    .map(|&(currency, units, cost)| {
                        (
                            currency,
                            units,
                            cost.map(|(date, per_unit, currency, label, merge)| {
                                (Some(date), per_unit, currency, label, merge)
                            }),
                        )
                    })
                    .collect();
                assert_eq!(actual_positions, expected_positions);
            }
        }
    }
}

fn init_tracing() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::from_default_env())
            .finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
    });
}
