//! The order of the currency groups and what booking works out, as a caller of
//! [book_with_residuals] sees them. The values are those of `bean-check` 3.2.3, except where the
//! defaults of [Tolerance] are tested.

use beancount_parser_lima as parser;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

use crate::{
    Booking, BookingError, BookingsAndResiduals, Inventory, LimaParserBookingTypes, LimaTolerance,
    PostingBookingError, PostingSpec, book_with_residuals,
};

/// A posting which a caller added for one currency of an auto posting.
#[derive(Clone, Debug)]
struct Fed<'a> {
    posting: &'a parser::Spanned<parser::Posting<'a>>,
    stands_in: bool,
}

impl<'a> PostingSpec for Fed<'a> {
    type Types = LimaParserBookingTypes<'a>;
    type CostSpec = parser::CostSpec<'a>;
    type PriceSpec = parser::PriceSpec<'a>;

    fn account(&self) -> &'a str {
        PostingSpec::account(self.posting)
    }

    fn units(&self) -> Option<Decimal> {
        PostingSpec::units(self.posting)
    }

    fn currency(&self) -> Option<&'a str> {
        PostingSpec::currency(self.posting)
    }

    fn cost(&self) -> Option<&Self::CostSpec> {
        PostingSpec::cost(self.posting)
    }

    fn price(&self) -> Option<&Self::PriceSpec> {
        PostingSpec::price(self.posting)
    }

    fn stands_in_for_auto(&self) -> bool {
        self.stands_in
    }
}

/// What a caller sees of one transaction: each posting's units, cost and price, and the groups.
#[derive(PartialEq, Debug)]
struct Seen {
    units: Vec<Decimal>,
    costs: Vec<Decimal>,
    /// The units of each lot taken or added, as written.
    lot_units: Vec<String>,
    prices: Vec<(Decimal, String)>,
    currencies: Vec<String>,
    /// The commodity of each position now in an account the transaction added to.
    held: Vec<String>,
}

/// Book the last transaction of `source` after those before it, under STRICT. The postings at
/// `stand_ins` of the last one stand in for an auto posting.
fn booked(source: &str, stand_ins: &[usize]) -> Result<Seen, BookingError> {
    booked_by(Booking::Strict, source, stand_ins)
}

/// As [booked], under another method.
fn booked_by(method: Booking, source: &str, stand_ins: &[usize]) -> Result<Seen, BookingError> {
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
    let mut inventory: Inventory<LimaParserBookingTypes> = Inventory::default();
    let mut seen = None;
    let transactions = directives.iter().filter_map(|d| match d.variant() {
        parser::DirectiveVariant::Transaction(t) => Some((*d.date().item(), t)),
        _ => None,
    });
    let count = transactions.clone().count();
    for (at, (date, transaction)) in transactions.enumerate() {
        let last = at + 1 == count;
        let fed = transaction
            .postings()
            .enumerate()
            .map(|(i, posting)| Fed {
                posting,
                stands_in: last && stand_ins.contains(&i),
            })
            .collect::<Vec<_>>();
        let postings = fed.iter().collect::<Vec<_>>();
        let BookingsAndResiduals {
            bookings,
            currencies,
            ..
        } = book_with_residuals(
            date,
            &postings,
            &tolerance,
            |account| inventory.get(&account),
            |_| method,
        )?;
        seen = Some(Seen {
            units: bookings
                .interpolated_postings
                .iter()
                .map(|p| p.units)
                .collect(),
            lot_units: bookings
                .interpolated_postings
                .iter()
                .filter_map(|p| p.cost.as_ref())
                .flat_map(|costs| costs.iter().map(|(_, c)| c.units.to_string()))
                .collect(),
            costs: bookings
                .interpolated_postings
                .iter()
                .filter_map(|p| p.cost.as_ref())
                .flat_map(|costs| costs.iter().map(|(_, c)| c.per_unit))
                .collect(),
            prices: bookings
                .interpolated_postings
                .iter()
                .filter_map(|p| p.price.as_ref())
                .map(|price| (price.per_unit, price.currency.to_string()))
                .collect(),
            currencies: currencies.iter().map(ToString::to_string).collect(),
            held: bookings
                .updated_inventory
                .iter()
                .filter(|(account, _)| **account == "Assets:X")
                .flat_map(|(_, positions)| positions.iter())
                .map(|position| position.currency.to_string())
                .collect(),
        });
        for (account, positions) in bookings.updated_inventory {
            inventory.insert(account, positions);
        }
    }
    Ok(seen.expect("no transaction in test data"))
}

const HELD: &str = r#"
2026-01-02 *
  Assets:S  10 AAA {1 EUR}
  Assets:C  -10 EUR
"#;

fn after_holding(postings: &str, stand_ins: &[usize]) -> Seen {
    booked(&format!("{HELD}\n2026-01-04 *\n{postings}"), stand_ins)
        .unwrap_or_else(|e| panic!("unexpected failure {e} for\n{postings}"))
}

#[test]
fn groups_are_in_the_order_of_the_first_posting_which_names_their_currency() {
    // only the lots say the sale is in euros, so the posting which names them comes first
    let seen = after_holding(
        "  Assets:S  -1 AAA {}\n  Assets:C  5 USD\n  Assets:C  -5 USD\n  Assets:C  1 EUR\n",
        &[],
    );
    assert_eq!(seen.currencies, ["USD", "EUR"]);
    // and where none does, the first one told it from the lots has its place
    let seen = after_holding(
        "  Assets:S  -1 AAA {}\n  Assets:C  5 USD\n  Assets:C  -5 USD\n  Assets:C  5 GBP\n  Assets:C  -5 GBP\n",
        &[],
    );
    assert_eq!(seen.currencies, ["EUR", "USD", "GBP"]);
}

#[test]
fn a_posting_which_stands_in_for_an_auto_posting_does_not_order_the_groups() {
    let postings = "  Assets:C  0 GBP\n  Assets:C  5 USD\n  Assets:C  -5 GBP\n";
    assert_eq!(after_holding(postings, &[]).currencies, ["GBP", "USD"]);
    assert_eq!(after_holding(postings, &[0]).currencies, ["USD", "GBP"]);
}

#[test]
fn a_second_auto_posting_is_objected_to_after_every_posting_has_a_currency() {
    let source = "\n2026-01-04 *\n  Assets:C\n  Assets:C\n  Assets:S  1 BBB {2}\n";
    assert_eq!(
        booked(source, &[]),
        Err(BookingError::Posting(
            2,
            PostingBookingError::CannotInferAnything
        ))
    );
}

#[test]
fn a_cost_is_worked_out_from_a_sum_too_small_to_count_against_the_balance() {
    let seen = after_holding(
        "  Assets:C  -100.001 EUR\n  Assets:C  100.00 EUR\n  Assets:X  4 BBB {EUR}\n",
        &[],
    );
    assert_eq!(seen.costs, [dec!(0.00025)]);
}

#[test]
fn a_price_worked_out_has_no_sign() {
    let seen = after_holding("  Assets:C  5 EUR\n  Assets:X  2 BBB @ EUR\n", &[]);
    assert_eq!(seen.prices, [(dec!(2.5), "EUR".to_string())]);
}

#[test]
fn a_price_which_names_no_currency_takes_the_one_the_lots_cost_not_the_cash_held() {
    let held = "\n2026-01-02 *\n  Assets:S  10 AAA {1 EUR}\n  Assets:X  10 USD\n  Assets:C  -10 EUR\n  Assets:C  -10 USD\n";
    let sale = |account: &str| {
        format!(
            "{held}\n2026-01-04 *\n  Assets:{account}  5 BBB @ 2\n  Assets:C  -10 EUR\n  Assets:C  -1 GBP\n  Assets:C  1 GBP\n"
        )
    };
    assert_eq!(
        booked(&sale("S"), &[]).unwrap().prices,
        [(dec!(2), "EUR".to_string())]
    );
    assert_eq!(
        booked(&sale("X"), &[]),
        Err(BookingError::Posting(
            0,
            PostingBookingError::CannotInferAnything
        ))
    );
}

#[test]
fn a_posting_with_braces_alone_lacks_numbers_and_is_no_auto_posting() {
    let source = format!("{HELD}\n2026-01-04 *\n  Assets:S  {{}}\n  Assets:C  5 EUR\n  Assets:C\n");
    assert_eq!(
        booked(&source, &[]),
        Err(BookingError::Posting(
            0,
            PostingBookingError::TooManyMissingNumbers
        ))
    );
}

#[test]
fn without_units_or_currency_the_account_must_hold_exactly_one_commodity() {
    for held in [
        "  Assets:X  1 USD\n  Assets:C  -1 USD",
        "  Assets:S  0 AAA",
        "  Assets:S  5 AAA\n  Assets:S  -5 AAA",
        "  Assets:S  10 AAA {1 EUR}\n  Assets:C  -10 EUR\n  Assets:S  5 USD\n  Assets:C  -5 USD",
    ] {
        let source = format!(
            "\n2026-01-02 *\n{held}\n\n2026-01-04 *\n  Assets:S  {{EUR}}\n  Assets:C  5 EUR\n"
        );
        assert_eq!(
            booked(&source, &[]),
            Err(BookingError::Posting(
                0,
                PostingBookingError::CannotInferAnything
            )),
            "{held}"
        );
    }
}

#[test]
fn a_posting_with_no_commodity_is_booked_in_that_of_its_account() {
    let source = "\n2026-01-02 *\n  Assets:S  2 AAA {4 EUR}\n  Assets:C\n\n2026-01-04 *\n  Assets:S  -2 {}\n  Assets:C  8 EUR\n";
    let sources = parser::BeancountSources::from(source);
    let parser = parser::BeancountParser::new(&sources);
    let parser::ParseSuccess {
        directives,
        options,
        ..
    } = parser.parse().ok().expect("test data");
    let tolerance: LimaTolerance = (&options).into();
    let mut inventory: Inventory<LimaParserBookingTypes> = Inventory::default();
    let mut sold = Vec::new();
    for directive in &directives {
        let parser::DirectiveVariant::Transaction(transaction) = directive.variant() else {
            continue;
        };
        let postings = transaction.postings().collect::<Vec<_>>();
        let booked = crate::book(
            *directive.date().item(),
            &postings,
            &tolerance,
            |account| inventory.get(&account),
            |_| Booking::Strict,
        );
        let booked = booked.expect("booked");
        sold = booked
            .interpolated_postings
            .iter()
            .map(|p| (p.units, p.currency))
            .collect();
        for (account, positions) in booked.updated_inventory {
            inventory.insert(account, positions);
        }
    }
    assert_eq!(sold, [(dec!(-2), "AAA"), (dec!(8), "EUR")]);
}

/// The posting of the transaction after [HELD] which booking finds nothing to say the commodity of.
fn no_commodity(postings: &str) -> Result<Seen, BookingError> {
    booked(&format!("{HELD}\n2026-01-04 *\n{postings}"), &[])
}

#[test]
fn a_second_auto_posting_is_objected_to_before_a_commodity_nothing_says() {
    let postings = "  Assets:X  {10 EUR}\n  Assets:C\n  Assets:C\n";
    assert_eq!(
        no_commodity(postings),
        Err(BookingError::Posting(
            2,
            PostingBookingError::AmbiguousAutoPost
        ))
    );
}

#[test]
fn units_with_no_commodity_need_one_from_the_account_before_anything_is_booked() {
    // the sale written first asks for more than is held, which is found only later
    for posting in ["7 {GBP}", "7 {}", "0 {EUR}", "7 @ 2 EUR"] {
        let postings =
            format!("  Assets:S  -50 AAA {{}}\n  Assets:X  {posting}\n  Assets:C  -10 EUR\n");
        assert_eq!(
            no_commodity(&postings),
            Err(BookingError::Posting(
                1,
                PostingBookingError::CannotInferAnything
            )),
            "{posting}"
        );
    }
}

#[test]
fn of_two_postings_with_no_commodity_the_first_written_is_blamed() {
    // the first can't be told its group, the second can
    let postings =
        "  Assets:X  -1 AAA {}\n  Assets:X  {2 EUR}\n  Assets:C  -2 USD\n  Assets:C  2 USD\n";
    assert_eq!(
        no_commodity(postings),
        Err(BookingError::Posting(
            0,
            PostingBookingError::CannotInferAnything
        ))
    );
}

// A posting whose group is inferred comes after those which name their currency, so the one
// written first is not the one blamed.
#[test]
fn a_missing_commodity_is_asked_for_group_by_group() {
    let postings = "  Assets:T  1 {2}\n  Assets:X  3 {2 EUR}\n  Assets:C\n";
    assert_eq!(
        no_commodity(postings),
        Err(BookingError::Posting(
            1,
            PostingBookingError::CannotInferAnything
        ))
    );
}

// Booked with the commodity of the account, so what is wrong with it there is found.
#[test]
fn a_posting_with_no_commodity_fails_as_one_in_that_of_its_account_does() {
    let failed = |posting| Err(BookingError::Posting(0, posting));
    assert_eq!(
        no_commodity("  Assets:S  7 {}\n  Assets:C  10 EUR\n"),
        failed(PostingBookingError::InferredNegativeCostPerUnit)
    );
    assert_eq!(
        no_commodity("  Assets:S  -50 {}\n  Assets:C  10 EUR\n"),
        failed(PostingBookingError::NotEnoughLotsToReduce)
    );
    assert_eq!(
        no_commodity("  Assets:S  -1 {9 EUR}\n  Assets:C  9 EUR\n"),
        failed(PostingBookingError::NoPositionMatches)
    );
}

// A row has the digits of the smaller of what the lot holds and what is left to sell, and the
// lot's where they are equal. STRICT and FIFO take different ways there.
#[test]
fn a_lot_taken_whole_is_written_as_it_was_held() {
    let lots = |held: &str, sales: &str| {
        let source =
            format!("\n2026-01-02 *\n{held}  Assets:C\n\n2026-01-04 *\n{sales}  Assets:C\n");
        booked(&source, &[]).map(|seen| seen.lot_units)
    };
    let lot = "  Assets:S  2.00 AAA {1 USD}\n";
    assert_eq!(lots(lot, "  Assets:S  -2 AAA {}\n").unwrap(), ["-2.00"]);
    assert_eq!(
        lots("  Assets:S  2 AAA {1 USD}\n", "  Assets:S  -2.00 AAA {}\n").unwrap(),
        ["-2"]
    );
    assert_eq!(lots(lot, "  Assets:S  -1 AAA {}\n").unwrap(), ["-1"]);
    // the second sale takes what the first left, which has the digits of the lot
    assert_eq!(
        lots(
            "  Assets:S  5.00 AAA {1 USD}\n",
            "  Assets:S  -2.0 AAA {}\n  Assets:S  -3 AAA {}\n"
        )
        .unwrap(),
        ["-2.0", "-3.00"]
    );
}

// A posting can be matched with a lot of its own sign, where the account holds the other sign
// without a cost: the digits are the lot's, the sign stays the posting's and the lot grows.
#[test]
fn a_tie_with_a_lot_of_the_same_sign_keeps_the_sign() {
    let held = "\n2026-01-02 *\n  Assets:S  5.00 AAA {1 USD}\n  Assets:C\n\n2026-01-03 *\n  Assets:S  -9 AAA\n  Assets:C  9 AAA\n";
    let more = "\n2026-01-04 *\n  Assets:S  5.000 AAA {1 USD}\n  Assets:C\n";
    let seen = booked(&format!("{held}{more}"), &[]).unwrap();
    assert_eq!(seen.lot_units, ["5.00"]);
    let sale = "\n2026-01-05 *\n  Assets:S  -10 AAA {}\n  Assets:C\n";
    let seen = booked(&format!("{held}{more}{sale}"), &[]).unwrap();
    assert_eq!(seen.lot_units, ["-10.00"]);
}

// The lots kept are those left by the postings applied one after the other: a lot topped up before
// it is sold from stays where it is, and only one which reaches zero on the way comes back last.
#[test]
fn the_lots_keep_their_places_as_if_the_postings_were_applied_one_by_one() {
    let held = "\n2026-01-02 *\n  Assets:S  3 AAA {1 USD}\n  Assets:S  2 AAA {2 USD}\n  Assets:C\n";
    let rows = |mixed: &str, left: &str| {
        let source = format!(
            "{held}\n2026-01-03 *\n{mixed}  Assets:C\n\n2026-01-04 *\n  Assets:S  -{left} AAA {{}}\n  Assets:C\n"
        );
        booked(&source, &[]).unwrap().lot_units
    };
    let buy = "  Assets:S  7 AAA {1 USD, 2026-01-02}\n";
    let sale = "  Assets:S  -3 AAA {1 USD}\n";
    assert_eq!(rows(&format!("{buy}{sale}"), "9"), ["-7", "-2"]);
    assert_eq!(rows(&format!("{sale}{buy}"), "9"), ["-2", "-7"]);
}

// Costs equal in value and written with other digits are one lot, which has the digits of the last
// posting applied to it, in the order written. A sale is applied with the digits of its row, which
// are those held before its transaction.
#[test]
fn a_lot_has_the_cost_digits_of_the_last_posting_applied_to_it() {
    // the costs of the rows of the last transaction, as written
    let rows = |transactions: &[&str]| {
        let source = transactions
            .iter()
            .zip(2..)
            .map(|(postings, day)| {
                // the cash, where it is not written
                let cash = if postings.contains("Assets:C") {
                    ""
                } else {
                    "  Assets:C\n"
                };
                format!("\n2026-01-0{day} *\n{postings}{cash}")
            })
            .collect::<String>();
        booked(&source, &[])
            .unwrap()
            .costs
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    let held = "  Assets:S  5 AAA {7.00 EUR}\n";
    let sale = "  Assets:S  -1 AAA {}\n";
    // what a sale shows after these transactions
    let after = |between: &[&str]| rows(&[&[held], between, &[sale]].concat());

    let buy_4 = "  Assets:S  1 AAA {7.0000 EUR, 2026-01-02}\n";
    let buy_3 = "  Assets:S  1 AAA {7.000 EUR, 2026-01-02}\n";
    let buy_1 = "  Assets:S  1 AAA {7.0 EUR, 2026-01-02}\n";
    assert_eq!(after(&[buy_4]), ["7.0000"]);
    assert_eq!(after(&[buy_4, buy_3, buy_1]), ["7.0"]);

    let sale_4 = "  Assets:S  -1 AAA {7.0000 EUR}\n";
    assert_eq!(rows(&[held, sale_4]), ["7.00"]);
    assert_eq!(after(&[sale_4]), ["7.00"]);

    let sale_7 = "  Assets:S  -1 AAA {7 EUR}\n";
    let bought_then_sold = format!("{buy_4}{sale_7}");
    assert_eq!(rows(&[held, &bought_then_sold]), ["7.0000", "7.00"]);
    assert_eq!(after(&[&bought_then_sold]), ["7.00"]);
    assert_eq!(after(&[&format!("{sale_7}{buy_4}")]), ["7.0000"]);
    assert_eq!(after(&[&format!("{buy_4}{sale_7}{buy_1}")]), ["7.0"]);
    let two_bought_five_sold =
        "  Assets:S  2 AAA {7.0000 EUR, 2026-01-02}\n  Assets:S  -5 AAA {7 EUR}\n";
    assert_eq!(after(&[two_bought_five_sold]), ["7.00"]);

    let short = "  Assets:S  -5 AAA {7.00 EUR}\n";
    let shorter = "  Assets:S  -1 AAA {7.0000 EUR, 2026-01-02}\n";
    let bought_back = "  Assets:S  6 AAA {}\n";
    assert_eq!(rows(&[short, shorter, bought_back]), ["7.0000"]);

    let buy_2 = "  Assets:S  1 AAA {7.00 EUR, 2026-01-02}\n";
    assert_eq!(after(&[&format!("{buy_2}{buy_4}")]), ["7.0000"]);
    // a cost worked out has its place among those written: its digits are those of the cash
    let worked_out = "  Assets:S  1 AAA {EUR, 2026-01-02}\n";
    let paid = "  Assets:C  -14.00000 EUR\n";
    assert_eq!(after(&[&format!("{worked_out}{buy_3}{paid}")]), ["7.000"]);
    assert_eq!(after(&[&format!("{buy_3}{worked_out}{paid}")]), ["7.00000"]);
}

// The same over several lots, in the order FIFO takes them.
#[test]
fn the_last_of_several_lots_taken_whole_is_written_as_it_was_held() {
    let inventory_of = "\n2026-01-02 *\n  Assets:S  2 AAA {1 USD}\n  Assets:S  3.0 AAA {2 USD}\n  Assets:S  4 AAA {3 USD}\n  Assets:C\n";
    let sale = "\n2026-01-04 *\n  Assets:S  -5.00 AAA {}\n  Assets:C\n";
    let seen = booked_by(Booking::Fifo, &format!("{inventory_of}{sale}"), &[]).unwrap();
    assert_eq!(seen.lot_units, ["-2", "-3.0"]);
}

#[test]
fn units_and_the_number_of_a_cost_both_left_out_are_two_numbers_missing() {
    let source = "\n2026-01-04 *\n  Assets:X  BBB {EUR}\n  Assets:C  5 EUR\n";
    assert_eq!(
        booked(source, &[]),
        Err(BookingError::Posting(
            0,
            PostingBookingError::TooManyMissingNumbers
        ))
    );
}

// Seen at the limit of Decimal: added to 1e28 one at a time, 0.3 and 0.4 are each rounded away,
// while their 0.7 is rounded up.
#[test]
fn the_weights_of_the_lots_reduced_are_summed_one_at_a_time() {
    let held = "\n2026-01-02 *\n  Assets:S  1.0 AAA {0.3 USD}\n  Assets:S  1.0 AAA {0.4 USD}\n  Assets:C  -0.7 USD\n";
    let sale = "\n2026-01-04 *\n  Assets:C  -10000000000000000000000000000 USD\n  Assets:S  -2.0 AAA {}\n  Assets:X  1 BBB {USD}\n";
    let seen = booked(&format!("{held}{sale}"), &[]).unwrap();
    assert_eq!(
        seen.costs.last(),
        Some(&dec!(10000000000000000000000000000))
    );
}

#[test]
fn units_left_out_with_nothing_left_for_them_add_nothing() {
    let paid = "  Assets:C  -100 EUR\n  Assets:C  100 EUR\n";
    for posting in ["Assets:X  BBB {3 EUR}", "Assets:X  BBB @ 3 EUR"] {
        let seen = after_holding(&format!("{paid}  {posting}\n"), &[]);
        assert_eq!(seen.costs, [] as [Decimal; 0], "{posting}");
        assert_eq!(seen.prices, [], "{posting}");
        assert_eq!(seen.held, [] as [String; 0], "{posting}");
    }
}

// A caller which overrides none of the hooks of the tolerance gets the weights and units rounded
// as before.
#[test]
fn by_default_a_weight_and_units_left_out_are_rounded_to_the_places_of_what_they_come_from() {
    // 1.5 at 1.333 weighs 2.0, to the places of the units, so that the cost is 8.0 / 4
    let seen = after_holding(
        "  Assets:X  1.5 BBB {1.333 EUR}\n  Assets:C  -10 EUR\n  Assets:X  4 CCC {EUR}\n",
        &[],
    );
    assert_eq!(seen.costs, [dec!(1.333), dec!(2)]);
    let seen = after_holding("  Assets:C  -10.00 EUR\n  Assets:X  BBB {3 EUR}\n", &[]);
    assert_eq!(seen.units, [dec!(-10.00), dec!(3.33)]);
}
