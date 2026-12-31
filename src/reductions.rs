use hashbrown::{HashMap, HashSet};
use std::{cmp::Reverse, fmt::Debug};

use crate::BookingTypes;

use super::{
    AnnotatedPosting, BookedOrUnbookedPosting, Booking, BookingError, Cost, CostSpec, Interpolated,
    Inventory, Number, Position, Positions, PostingBookingError, PostingCost, PostingCosts,
    PostingSpec, TransactionBookingError,
};

#[derive(Debug)]
pub(crate) struct Reductions<'p, B, P>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
{
    pub(crate) updated_inventory: Inventory<B>,
    pub(crate) postings: Vec<BookedOrUnbookedPosting<'p, B, P>>,
}

/// Book the reductions among one currency group's postings.
///
/// `inventory` is what was held before the transaction, and `changed_by_earlier_groups` what the
/// accounts hold which the groups booked before this one have changed. Lots are matched against
/// what is left of both, among those whose cost is in `cost_currency`, the group's own: no other
/// group touches those. Whether a posting reduces at all is judged on what was held before and
/// this group's own reductions, whatever other groups have bought or sold.
pub(crate) fn book_reductions<'a, 'c, 'p, B, P, I, M>(
    cost_currency: &B::Currency,
    annotateds: Vec<AnnotatedPosting<'p, P, B::Currency>>,
    changed_by_earlier_groups: &'c Inventory<B>,
    inventory: I,
    method: M,
) -> Result<Reductions<'p, B, P>, BookingError>
where
    B: BookingTypes + 'a + 'c,
    P: PostingSpec<Types = B> + Debug,
    I: Fn(B::Account) -> Option<&'a Positions<B>> + Copy,
    M: Fn(B::Account) -> Booking + Copy,
{
    let mut updated_inventory = HashMap::default();
    let mut costed_postings = Vec::default();

    for annotated in annotateds {
        let account = annotated.posting.account();
        let before = inventory(account.clone());
        let left = updated_inventory
            .get(&account)
            .or_else(|| changed_by_earlier_groups.get(&account))
            .or(before);

        let Reduced {
            reducing_posting: costed_posting,
            updated_positions,
        } = reduce(
            annotated,
            cost_currency,
            method(account.clone()),
            before,
            left,
        )?;

        costed_postings.push(costed_posting);
        if let Some(updated_positions) = updated_positions {
            updated_inventory.insert(account, updated_positions);
        }
    }

    Ok(Reductions {
        updated_inventory: updated_inventory.into(),
        postings: costed_postings,
    })
}

struct Reduced<'p, B, P>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
{
    reducing_posting: BookedOrUnbookedPosting<'p, B, P>,
    updated_positions: Option<Positions<B>>,
}

fn reduce<'a, 'p, B, P>(
    annotated: AnnotatedPosting<'p, P, B::Currency>,
    cost_currency: &B::Currency,
    method: Booking,
    before: Option<&Positions<B>>,
    previous_positions: Option<&Positions<B>>,
) -> Result<Reduced<'p, B, P>, BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
{
    use BookedOrUnbookedPosting::*;

    if method != Booking::None
        && let (
            Some(posting_currency),
            Some(posting_units),
            Some(_posting_cost),
            Some(before),
            Some(positions),
        ) = (
            &annotated.currency,
            annotated.posting.units(),
            annotated.posting.cost(),
            before,
            previous_positions,
        )
    {
        if !is_potential_reduction(
            posting_units,
            posting_currency,
            cost_currency,
            before,
            positions,
        ) {
            return Ok(Reduced {
                reducing_posting: Unbooked(annotated),
                updated_positions: None,
            });
        }

        // find positions whose costs match what we have
        let mut matched = match_positions(
            posting_currency,
            cost_currency,
            annotated.posting.cost(),
            positions,
        );

        if matched.is_empty() {
            // a group in the commodity's own currency is one nothing else could name
            let error = if cost_currency == posting_currency
                && several_cost_currencies(posting_currency, annotated.posting.cost(), positions)
            {
                PostingBookingError::MultipleCostCurrenciesMatch
            } else {
                PostingBookingError::NoPositionMatches
            };
            return Err(BookingError::Posting(annotated.idx, error));
        }

        // Date ordering considers all matches, even those skipped below because of their sign.
        if matches!(method, Booking::Fifo | Booking::Lifo) {
            check_matched_dates(annotated.idx, positions, &matched)?;
        }

        // an account can hold lots of both signs, and the ordered methods consume only those
        // opposite in sign to the posting
        if matches!(method, Booking::Fifo | Booking::Lifo | Booking::Hifo) {
            matched.retain(|i| positions[*i].units.sign() != posting_units.sign());
            check_sufficient_matched_units(posting_units, annotated.idx, positions, &matched)?;
        }
        // the order the lots are taken and listed in; the sorts are stable, so lots which tie
        // stay in the order they were added
        sort_by_method(&mut matched, positions, method);

        if matched.len() == 1 {
            let (reducing_posting, updated_positions) = reduce_matched_position(
                posting_units,
                posting_currency,
                annotated.posting,
                annotated.idx,
                positions,
                matched[0],
            )?;

            Ok(Reduced {
                reducing_posting,
                updated_positions: Some(updated_positions),
            })
        } else if matches!(method, Booking::Strict | Booking::StrictWithSize)
            && is_sell_all_at_cost(posting_units, positions, &matched)?
        {
            let (reducing_posting, updated_positions) = reduce_all_sold_at_cost(
                posting_units,
                posting_currency,
                annotated.posting,
                annotated.idx,
                positions,
                matched,
            )?;

            Ok(Reduced {
                reducing_posting,
                updated_positions: Some(updated_positions),
            })
        } else {
            let (reducing_posting, updated_positions) = reduce_multiple_positions(
                posting_units,
                posting_currency,
                annotated.posting,
                annotated.idx,
                positions,
                matched,
                method,
            )?;

            Ok(Reduced {
                reducing_posting,
                updated_positions: Some(updated_positions),
            })
        }
    } else {
        Ok(Reduced {
            reducing_posting: Unbooked(annotated),
            updated_positions: None,
        })
    }
}

// Do any positions in this currency have a sign opposite to ours? Those with a cost in the
// group's currency are judged on what its reductions have left, all others on what was held before
// the transaction, which this group cannot have changed.
fn is_potential_reduction<B>(
    posting_units: B::Number,
    posting_currency: &B::Currency,
    cost_currency: &B::Currency,
    before: &Positions<B>,
    left: &Positions<B>,
) -> bool
where
    B: BookingTypes,
{
    let Some(sign) = posting_units.sign() else {
        return false;
    };
    let opposite_in = |positions: &Positions<B>, in_group: bool| {
        positions.iter().any(|pos| {
            // the sign first: it is cheap, and rules out every lot when more is bought
            pos.units.sign().is_some_and(|held| held != sign)
                && &pos.currency == posting_currency
                && pos
                    .cost
                    .as_ref()
                    .is_some_and(|cost| &cost.currency == cost_currency)
                    == in_group
        })
    };
    opposite_in(left, true) || opposite_in(before, false)
}

fn reduce_matched_position<'a, 'p, B, P>(
    posting_units: B::Number,
    posting_currency: &B::Currency,
    posting: &'p P,
    posting_idx: usize,
    previous_positions: &Positions<B>,
    matched_position_idx: usize,
) -> Result<(BookedOrUnbookedPosting<'p, B, P>, Positions<B>), BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
{
    use BookedOrUnbookedPosting::*;

    let Position {
        currency: _matched_currency,
        units: matched_units,
        cost: matched_cost,
    } = &previous_positions[matched_position_idx];

    if posting_units.abs() > matched_units.abs() {
        Err(BookingError::Posting(
            posting_idx,
            PostingBookingError::NotEnoughLotsToReduce,
        ))
    } else {
        // Book 'em, Danno!
        let matched_cost = matched_cost.as_ref().unwrap();
        let taken = as_held(posting_units, *matched_units);
        let updated_positions = Positions::from_previous(
            previous_positions
                .iter()
                .enumerate()
                .filter_map(|(i, pos)| {
                    if i == matched_position_idx {
                        // the lot takes the row's digits too
                        match pos.with_accumulated(taken) {
                            Ok(updated_pos) => {
                                (updated_pos.units != Number::zero()).then_some(Ok(updated_pos))
                            }
                            Err(e) => Some(Err(e)),
                        }
                    } else {
                        Some(Ok(pos.clone()))
                    }
                })
                .collect::<Result<Vec<_>, _>>()?,
        );

        Ok((
            Booked(Interpolated {
                posting,
                idx: posting_idx,
                units: posting_units,
                currency: posting_currency.clone(),
                cost: Some(PostingCosts {
                    cost_currency: matched_cost.currency.clone(),
                    adjustments: vec![PostingCost {
                        date: matched_cost.date,
                        units: taken,
                        per_unit: matched_cost.per_unit,
                        total: matched_cost.total,
                        label: matched_cost.label.as_ref().cloned(),
                        merge: matched_cost.merge,
                    }],
                }),
                price: None, // ignored in favour of cost
            }),
            updated_positions,
        ))
    }
}

// The units of a row. A lot taken whole is written with the digits it is held in, `-2.00` for `-2`
// of a lot of `2.00`; the sign stays that of the posting, which may be the lot's own.
fn as_held<N>(units: N, held: N) -> N
where
    N: Number + Copy,
{
    if units.abs() != held.abs() {
        units
    } else if units.sign() == held.sign() {
        held
    } else {
        -held
    }
}

// Sum the lots in inventory order before comparing. Including the sale in the sum
// can change the result at the number type's precision limit.
fn is_sell_all_at_cost<B>(
    posting_units: B::Number,
    positions: &Positions<B>,
    matched: &[usize],
) -> Result<bool, TransactionBookingError>
where
    B: BookingTypes,
{
    Ok(sum_matched_units(positions, matched)? == -posting_units)
}

fn reduce_multiple_positions<'a, 'p, B, P>(
    posting_units: B::Number,
    posting_currency: &B::Currency,
    posting: &'p P,
    posting_idx: usize,
    positions: &Positions<B>,
    mut matched: Vec<usize>,
    method: Booking,
) -> Result<(BookedOrUnbookedPosting<'p, B, P>, Positions<B>), BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
{
    match method {
        Booking::Fifo | Booking::Lifo | Booking::Hifo => reduce_ordered_positions(
            posting_units,
            posting_currency.clone(),
            cost_currency_of(positions, &matched),
            posting,
            posting_idx,
            positions,
            &matched,
        ),

        Booking::StrictWithSize => {
            matched.retain(|i| positions[*i].units == -posting_units);
            check_matched_dates(posting_idx, positions, &matched)?;
            let oldest_of_size = matched
                .into_iter()
                .min_by_key(|i| positions[*i].cost.as_ref().unwrap().date);

            if let Some(oldest) = oldest_of_size {
                reduce_matched_position(
                    posting_units,
                    posting_currency,
                    posting,
                    posting_idx,
                    positions,
                    oldest,
                )
            } else {
                Err(BookingError::Posting(
                    posting_idx,
                    PostingBookingError::AmbiguousMatches,
                ))
            }
        }

        _ => Err(BookingError::Posting(
            posting_idx,
            PostingBookingError::AmbiguousMatches,
        )),
    }
}

fn check_matched_dates<B>(
    posting_idx: usize,
    positions: &Positions<B>,
    matched: &[usize],
) -> Result<(), BookingError>
where
    B: BookingTypes,
{
    if matched.len() > 1
        && matched.iter().any(|i| {
            positions[*i]
                .cost
                .as_ref()
                .and_then(|cost| cost.date)
                .is_none()
        })
    {
        return Err(BookingError::Posting(
            posting_idx,
            PostingBookingError::AmbiguousMatches,
        ));
    }
    Ok(())
}

// Every matched position has a cost.
fn sort_by_method<B>(matched: &mut [usize], positions: &Positions<B>, method: Booking)
where
    B: BookingTypes,
{
    let cost = |i: &usize| positions[*i].cost.as_ref().unwrap();
    match method {
        Booking::Fifo => matched.sort_by_key(|i| cost(i).date),
        Booking::Lifo => matched.sort_by_key(|i| Reverse(cost(i).date)),
        Booking::Hifo => matched.sort_by_key(|i| Reverse(cost(i).per_unit)),
        Booking::Strict | Booking::StrictWithSize | Booking::None | Booking::Average => {}
    }
}

fn reduce_ordered_positions<'a, 'p, B, P>(
    posting_units: B::Number,
    posting_currency: B::Currency,
    cost_currency: B::Currency,
    posting: &'p P,
    posting_idx: usize,
    positions: &Positions<B>,
    matched: &[usize],
) -> Result<(BookedOrUnbookedPosting<'p, B, P>, Positions<B>), BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
{
    use BookedOrUnbookedPosting::*;

    let mut remaining_units = posting_units;
    let mut updated_position_units = positions.iter().map(|p| p.units).collect::<Vec<_>>();
    let mut adjustments = Vec::default();

    for i in matched {
        let cost_i = positions[*i].cost.as_ref().unwrap();
        let consumed = if remaining_units.abs() <= updated_position_units[*i].abs() {
            remaining_units
        } else {
            -updated_position_units[*i]
        };

        // the row's units, which the lot takes too
        let row = as_held(consumed, updated_position_units[*i]);
        updated_position_units[*i] = updated_position_units[*i]
            .checked_add(row)
            .ok_or(TransactionBookingError::Overflow)?;
        remaining_units = remaining_units
            .checked_sub(consumed)
            .ok_or(TransactionBookingError::Overflow)?;

        adjustments.push(PostingCost {
            date: cost_i.date,
            units: row,
            per_unit: cost_i.per_unit,
            total: cost_i.total,
            label: cost_i.label.as_ref().cloned(),
            merge: cost_i.merge,
        });

        if remaining_units == B::Number::zero() {
            break;
        }
    }

    if remaining_units != B::Number::zero() {
        return Err(BookingError::Posting(
            posting_idx,
            PostingBookingError::NotEnoughLotsToReduce,
        ));
    }

    let updated_positions = Positions::from_previous(
        updated_position_units
            .into_iter()
            .enumerate()
            .filter_map(|(i, units)| {
                let position = &positions[i];
                // only a lot this sale emptied goes; a position which was already zero stays
                (units != B::Number::zero() || units == position.units).then_some(Position {
                    currency: position.currency.clone(),
                    units,
                    cost: position.cost.clone(),
                })
            })
            .collect::<Vec<_>>(),
    );

    Ok((
        Booked(Interpolated {
            posting,
            idx: posting_idx,
            units: posting_units,
            currency: posting_currency,
            cost: Some(PostingCosts {
                cost_currency,
                adjustments,
            }),
            price: None, // ignored in favour of cost
        }),
        updated_positions,
    ))
}

fn check_sufficient_matched_units<B>(
    posting_units: B::Number,
    posting_idx: usize,
    positions: &Positions<B>,
    matched: &[usize],
) -> Result<(), BookingError>
where
    B: BookingTypes,
{
    // short lots and the posting which buys them back have the signs of a sale reversed
    if posting_units.abs() <= sum_matched_units(positions, matched)?.abs() {
        Ok(())
    } else {
        Err(BookingError::Posting(
            posting_idx,
            PostingBookingError::NotEnoughLotsToReduce,
        ))
    }
}

fn sum_matched_units<B>(
    positions: &Positions<B>,
    matched: &[usize],
) -> Result<B::Number, TransactionBookingError>
where
    B: BookingTypes,
{
    matched.iter().try_fold(B::Number::zero(), |sum, i| {
        sum.checked_add(positions[*i].units)
            .ok_or(TransactionBookingError::Overflow)
    })
}

fn reduce_all_sold_at_cost<'a, 'p, B, P>(
    posting_units: B::Number,
    posting_currency: &B::Currency,
    posting: &'p P,
    posting_idx: usize,
    positions: &Positions<B>,
    matched: Vec<usize>,
) -> Result<(BookedOrUnbookedPosting<'p, B, P>, Positions<B>), BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
{
    use BookedOrUnbookedPosting::*;

    let cost_currency = cost_currency_of(positions, &matched);

    let matched_set = matched.iter().copied().collect::<HashSet<_>>();

    let updated_positions = Positions::from_previous(
        positions
            .iter()
            .enumerate()
            .filter_map(|(i, pos)| (!matched_set.contains(&i)).then_some(pos.clone()))
            .collect::<Vec<_>>(),
    );
    let adjustments = matched
        .iter()
        .map(|i| {
            let matched_position = &positions[*i];
            let matched_cost = matched_position.cost.clone().unwrap();
            PostingCost {
                date: matched_cost.date,
                units: -matched_position.units,
                per_unit: matched_cost.per_unit,
                total: matched_cost.total,
                label: matched_cost.label,
                merge: matched_cost.merge,
            }
        })
        .collect::<Vec<_>>();

    Ok((
        Booked(Interpolated {
            posting,
            idx: posting_idx,
            units: posting_units,
            currency: posting_currency.clone(),
            cost: Some(PostingCosts {
                cost_currency,
                adjustments,
            }),
            price: None, // ignored in favour of cost
        }),
        updated_positions,
    ))
}

// Matched positions all have a cost in one currency, and there is at least one.
fn cost_currency_of<B>(positions: &Positions<B>, matched: &[usize]) -> B::Currency
where
    B: BookingTypes,
{
    positions[matched[0]]
        .cost
        .as_ref()
        .unwrap()
        .currency
        .clone()
}

fn match_positions<B, CS>(
    posting_currency: &B::Currency,
    cost_currency: &B::Currency,
    cost_spec: Option<&CS>,
    positions: &Positions<B>,
) -> Vec<usize>
where
    B: BookingTypes,
    CS: CostSpec<Types = B> + Debug,
{
    positions
        .iter()
        .enumerate()
        .filter_map(|(i, pos)| {
            if &pos.currency != posting_currency {
                None
            } else {
                match (pos.cost.as_ref(), cost_spec) {
                    // the currency last, as comparing it costs more than what the spec names
                    (Some(pos_cost), Some(cost_spec)) => (cost_matches_spec(pos_cost, cost_spec)
                        && &pos_cost.currency == cost_currency)
                        .then_some(i),
                    _ => None,
                }
            }
        })
        .collect::<Vec<_>>()
}

// Do lots in more than one cost currency match what the spec names?
fn several_cost_currencies<B, CS>(
    posting_currency: &B::Currency,
    cost_spec: Option<&CS>,
    positions: &Positions<B>,
) -> bool
where
    B: BookingTypes,
    CS: CostSpec<Types = B> + Debug,
{
    let Some(cost_spec) = cost_spec else {
        return false;
    };
    let mut currencies = positions
        .iter()
        .filter(|pos| &pos.currency == posting_currency)
        .filter_map(|pos| pos.cost.as_ref())
        .filter(|cost| cost_matches_spec(*cost, cost_spec))
        .map(|cost| &cost.currency);
    currencies
        .next()
        .is_some_and(|first| currencies.any(|other| other != first))
}

fn cost_matches_spec<B, CS>(cost: &Cost<B>, cost_spec: &CS) -> bool
where
    B: BookingTypes,
    CS: CostSpec<Types = B>,
{
    // a currency the spec names is its group's, which the caller compares
    !(
        cost_spec.date().is_some_and(|date| Some(date) != cost.date)
            || cost_spec
                .per_unit()
                .is_some_and(|cost_spec_units| cost_spec_units != cost.per_unit)
            || cost_spec
                .label()
                .is_some_and(|cost_spec_label| cost.label != Some(cost_spec_label))
        // TODO merge
    )
}
