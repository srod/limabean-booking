use std::fmt::Debug;

use super::{
    AnnotatedPosting, BookedOrUnbookedPosting, BookingError, BookingTypes, CostSpec, Interpolated,
    Number, PostingBookingError, PostingCost, PostingCosts, PostingSpec, Price, PriceSpec, Sign,
    Tolerance, TransactionBookingError, tolerance_residual,
};

#[derive(Debug)]
pub(crate) struct Interpolation<'p, B, P>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
{
    pub(crate) booked_and_unbooked_postings: Vec<(
        Interpolated<'p, B, P>,
        bool, // booked
    )>,

    pub(crate) residual: Option<B::Number>,
}

pub(crate) fn interpolate_from_costed<'a, 'p, B, P, T>(
    date: B::Date,
    currency: &B::Currency,
    costeds: Vec<BookedOrUnbookedPosting<'p, B, P>>,
    tolerance: &T,
) -> Result<Interpolation<'p, B, P>, BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
    T: Tolerance<Types = B>,
{
    let mut weights = costeds
        .iter()
        .map(|c| c.weight(tolerance))
        .collect::<Result<Vec<_>, _>>()?;
    // What the sum is taken over: a posting which reduces several lots counts once for each, as
    // it is listed, since a number of limited precision does not add up to the same otherwise.
    let mut terms = Vec::with_capacity(costeds.len());
    for (costed, weight) in costeds.iter().zip(&weights) {
        match costed {
            BookedOrUnbookedPosting::Booked(Interpolated {
                cost: Some(costs), ..
            }) => {
                for adj in &costs.adjustments {
                    terms.push(
                        tolerance
                            .weight(adj.units, adj.per_unit)
                            .ok_or(TransactionBookingError::Overflow)?,
                    );
                }
            }
            _ => terms.extend(*weight),
        }
    }
    let mut residual = tolerance_residual(tolerance, terms.iter().copied(), currency)?;

    let unknown = weights
        .iter()
        .enumerate()
        .filter(|w| w.1.is_none())
        .map(|(i, _)| i)
        .collect::<Vec<_>>();

    // blamed on the first posting written which lacks a number
    let lacking = unknown
        .iter()
        .filter(|_| unknown.len() > 1)
        .map(|&i| &costeds[i])
        .chain(costeds.iter().filter(|c| c.lacks_two_numbers()))
        .map(|c| c.idx())
        .min();
    if let Some(idx) = lacking {
        return Err(BookingError::Posting(
            idx,
            PostingBookingError::TooManyMissingNumbers,
        ));
    }

    if let [i_unknown] = unknown[..] {
        // What a posting with a cost or price leaves out is worked out from the sum as it is,
        // also one too small to count against the balance.
        let weight = if costeds[i_unknown].is_converted() {
            sum_weights(&terms)?
        } else {
            residual.unwrap_or_default()
        };
        weights[i_unknown] = Some(-weight);
        residual = None;
    }

    let booked_and_unbooked_postings = costeds
        .into_iter()
        .zip(weights)
        .map(|(c, w)| match c {
            BookedOrUnbookedPosting::Unbooked(annotated) => {
                interpolate_from_annotated(date, currency, w.unwrap(), annotated, tolerance)
            }

            BookedOrUnbookedPosting::Booked(i) => Ok((i, true)),
        })
        .collect::<Result<Vec<_>, BookingError>>()?;

    Ok(Interpolation {
        booked_and_unbooked_postings,
        residual,
    })
}

/// The sum of the weights known, one at a time in the order written. The first is taken as it
/// is, and a sum which reaches zero forgets its terms, so their places are not those of what
/// is worked out from it.
fn sum_weights<N: Number>(weights: &[N]) -> Result<N, TransactionBookingError> {
    let mut sum: Option<N> = None;
    for &weight in weights {
        let next = match sum {
            Some(sum) => sum
                .checked_add(weight)
                .ok_or(TransactionBookingError::Overflow)?,
            None => weight,
        };
        sum = (next != N::zero()).then_some(next);
    }
    Ok(sum.unwrap_or_default())
}

pub(crate) fn interpolate_from_annotated<'a, 'p, B, P, T>(
    date: B::Date,
    group_currency: &B::Currency,
    weight: B::Number,
    annotated: AnnotatedPosting<'p, P, B::Currency>,
    tolerance: &T,
) -> Result<
    (
        Interpolated<'p, B, P>,
        bool, // booked
    ),
    BookingError,
>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
    T: Tolerance<Types = B>,
{
    match (
        units(
            annotated.posting,
            weight,
            group_currency,
            annotated.currency.as_ref(),
            tolerance,
        )?,
        annotated.currency,
        annotated.posting.cost(),
        annotated.posting.price(),
    ) {
        // no units at a cost to work out add nothing, whatever there is left to pay; neither
        // do units left out where there is nothing left for them
        (
            Some(UnitsAndConversion {
                units,
                conversion: None,
            }),
            Some(currency),
            cost,
            price,
        ) if units.sign().is_none()
            && (cost.is_some() || price.is_some() && annotated.posting.units().is_none()) =>
        {
            Ok((
                Interpolated {
                    posting: annotated.posting,
                    idx: annotated.idx,
                    units,
                    currency,
                    cost: cost.map(|_| PostingCosts {
                        cost_currency: annotated
                            .cost_currency
                            .unwrap_or_else(|| group_currency.clone()),
                        adjustments: Vec::new(),
                    }),
                    price: None,
                },
                false,
            ))
        }
        (_, _, None, None) => {
            // simple case with no cost or price
            Ok((
                Interpolated {
                    posting: annotated.posting,
                    idx: annotated.idx,
                    units: weight,
                    currency: group_currency.clone(),
                    cost: None,
                    price: None,
                },
                false,
            ))
        }
        (
            Some(UnitsAndConversion {
                units,
                conversion: per_unit,
            }),
            Some(currency),
            Some(cost),
            _,
        ) => {
            // a cost which names no currency (`{}`, `{date}`) is in the currency it balances in
            let cost_currency = annotated.cost_currency.or_else(|| {
                (per_unit.is_some() && group_currency != &currency).then(|| group_currency.clone())
            });
            match (cost_currency, per_unit) {
                (Some(cost_currency), Some(conversion)) => {
                    if conversion.per_unit.sign() != Some(Sign::Negative) {
                        Ok((
                            Interpolated {
                                posting: annotated.posting,
                                idx: annotated.idx,
                                units,
                                currency,
                                cost: Some(PostingCosts {
                                    cost_currency,
                                    adjustments: vec![PostingCost {
                                        date: cost
                                            .date()
                                            .or_else(|| annotated.posting.units().map(|_| date)),
                                        units,
                                        per_unit: conversion.per_unit,
                                        total: conversion.total,
                                        label: cost.label(),
                                        merge: cost.merge(),
                                    }],
                                }),
                                price: None, // ignored in favour of cost
                            },
                            false,
                        ))
                    } else {
                        tracing::error!("InferredInvalidCostPerUnit {:?}", &conversion);
                        Err(BookingError::Posting(
                            annotated.idx,
                            PostingBookingError::InferredNegativeCostPerUnit,
                        ))
                    }
                }
                (None, Some(_)) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferCurrency,
                )),
                (Some(_), None) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferUnits,
                )),
                (None, None) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferAnything,
                )),
            }
        }

        (Some(UnitsAndConversion { units, conversion }), Some(currency), None, Some(price)) => {
            // price without cost
            let written = price.per_unit().is_some() || price.total().is_some();
            // a price which names no currency is in the currency it balances in
            let price_currency = annotated
                .price_currency
                .or_else(|| (group_currency != &currency).then(|| group_currency.clone()));
            match (conversion, price_currency) {
                (Some(mut conversion), Some(price_currency)) => {
                    // one worked out has no sign: a transaction it can't balance is left so
                    if !written {
                        conversion.per_unit = conversion.per_unit.abs();
                        conversion.total = conversion.total.abs();
                    }
                    if conversion.per_unit.sign() != Some(Sign::Negative) {
                        Ok((
                            Interpolated {
                                posting: annotated.posting,
                                idx: annotated.idx,
                                units,
                                currency,
                                cost: None,
                                price: Some(Price {
                                    per_unit: conversion.per_unit,
                                    total: Some(conversion.total),
                                    currency: price_currency,
                                }),
                            },
                            false,
                        ))
                    } else {
                        tracing::error!("InferredInvalidPricePerUnit {:?}", &conversion);
                        Err(BookingError::Posting(
                            annotated.idx,
                            PostingBookingError::InferredNegativePricePerUnit,
                        ))
                    }
                }
                (None, Some(_)) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferPricePerUnit,
                )),
                (Some(_), None) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferPriceCurrency,
                )),
                (None, None) => Err(BookingError::Posting(
                    annotated.idx,
                    PostingBookingError::CannotInferPrice,
                )),
            }
        }

        (None, Some(_), _, _) => Err(BookingError::Posting(
            annotated.idx,
            PostingBookingError::CannotInferUnits,
        )),
        (Some(_), None, _, _) => Err(BookingError::Posting(
            annotated.idx,
            PostingBookingError::CannotInferCurrency,
        )),
        (None, None, _, _) => Err(BookingError::Posting(
            annotated.idx,
            PostingBookingError::CannotInferAnything,
        )),
    }
}

#[derive(Clone, Debug)]
struct UnitsAndConversion<N> {
    units: N,
    conversion: Option<Conversion<N>>,
}

#[derive(Clone, Debug)]
struct Conversion<N> {
    per_unit: N,
    total: N,
}

// infer the units once we know the weight
fn units<B, P, T>(
    posting: &P,
    weight: B::Number,
    currency: &B::Currency,
    annotated_currency: Option<&B::Currency>,
    tolerance: &T,
) -> Result<Option<UnitsAndConversion<B::Number>>, TransactionBookingError>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
    T: Tolerance<Types = B>,
{
    tracing::debug!(
        "units, currency {}, annotated currency {:?}, weight {}, posting {:?}",
        currency,
        annotated_currency,
        weight,
        posting
    );
    if let Some(cost_spec) = posting.cost() {
        units_from_cost_spec(
            posting.units(),
            weight,
            cost_spec,
            annotated_currency,
            tolerance,
        )
    } else if let Some(price_spec) = posting.price() {
        units_from_price_spec(
            posting.units(),
            weight,
            price_spec,
            annotated_currency,
            tolerance,
        )
    } else {
        Ok(posting.units().map(|units| UnitsAndConversion {
            units,
            conversion: None,
        }))
    }
}

fn units_from_cost_spec<B, CS, T>(
    posting_units: Option<B::Number>,
    weight: B::Number,
    cost_spec: &CS,
    currency: Option<&B::Currency>,
    tolerance: &T,
) -> Result<Option<UnitsAndConversion<B::Number>>, TransactionBookingError>
where
    B: BookingTypes,
    CS: CostSpec<Types = B> + Debug,
    T: Tolerance<Types = B>,
{
    tracing::debug!(
        "units_from_cost_spec weight {}, posting-units {:?}, cost-per-unit {:?}, cost-total {:?}",
        weight,
        posting_units,
        cost_spec.per_unit(),
        cost_spec.total()
    );
    match (posting_units, cost_spec.per_unit(), cost_spec.total()) {
        (Some(units), Some(per_unit), total) => {
            let total = total_or_product(total, units, per_unit)?;
            Ok(Some(UnitsAndConversion {
                units,
                conversion: Some(Conversion { per_unit, total }),
            }))
        }
        (None, Some(per_unit), total) => {
            units_left_out::<B, T>(weight, per_unit, total, currency, tolerance)
        }
        (Some(units), None, Some(cost_total)) => infer_per_unit::<B>(cost_total, units),
        // nothing to divide by
        (Some(units), None, None) if units.sign().is_none() => Ok(Some(UnitsAndConversion {
            units,
            conversion: None,
        })),
        (Some(units), None, None) => infer_per_unit::<B>(weight, units),
        (None, None, _) => Ok(None),
    }
}

// the total as specified, otherwise units times per-unit, which is only computed when needed
fn total_or_product<N: Number>(
    total: Option<N>,
    units: N,
    per_unit: N,
) -> Result<N, TransactionBookingError> {
    match total {
        Some(total) => Ok(total),
        None => units
            .checked_mul(per_unit)
            .ok_or(TransactionBookingError::Overflow),
    }
}

fn units_from_price_spec<B, PS, T>(
    posting_units: Option<B::Number>,
    weight: B::Number,
    price_spec: &PS,
    currency: Option<&B::Currency>,
    tolerance: &T,
) -> Result<Option<UnitsAndConversion<B::Number>>, TransactionBookingError>
where
    B: BookingTypes,
    PS: PriceSpec<Types = B> + Debug,
    T: Tolerance<Types = B>,
{
    match (posting_units, price_spec.per_unit(), price_spec.total()) {
        (Some(units), Some(per_unit), total) => {
            let total = total_or_product(total, units, per_unit)?;
            Ok(Some(UnitsAndConversion {
                units,
                conversion: Some(Conversion { per_unit, total }),
            }))
        }
        (None, Some(per_unit), total) => {
            units_left_out::<B, T>(weight, per_unit, total, currency, tolerance)
        }
        (Some(units), None, Some(price_total)) => infer_per_unit::<B>(price_total, units),
        (Some(units), None, None) => infer_per_unit::<B>(weight, units),
        (None, None, _) => Ok(None),
    }
}

fn units_left_out<B, T>(
    weight: B::Number,
    per_unit: B::Number,
    total: Option<B::Number>,
    currency: Option<&B::Currency>,
    tolerance: &T,
) -> Result<Option<UnitsAndConversion<B::Number>>, TransactionBookingError>
where
    B: BookingTypes,
    T: Tolerance<Types = B>,
{
    // nothing left for them is no units, however they would be written
    if weight.sign().is_none() {
        return Ok(Some(UnitsAndConversion {
            units: B::Number::zero(),
            conversion: None,
        }));
    }
    let Some(units) = tolerance.units_left_out(weight, per_unit, currency) else {
        return Ok(None);
    };
    let total = total_or_product(total, units, per_unit)?;
    Ok(Some(UnitsAndConversion {
        units,
        conversion: Some(Conversion { per_unit, total }),
    }))
}

fn infer_per_unit<B>(
    total: B::Number,
    units: B::Number,
) -> Result<Option<UnitsAndConversion<B::Number>>, TransactionBookingError>
where
    B: BookingTypes,
{
    let per_unit = total.checked_div(units);
    // TODO scale according to tolerance
    Ok(Some(UnitsAndConversion {
        units,
        conversion: per_unit.map(|per_unit| Conversion { per_unit, total }),
    }))
}
