use hashbrown::{HashMap, HashSet};
use std::fmt::Debug;

use super::{
    AnnotatedPosting, BookingError, BookingTypes, CostSpec, Number, OrderedMapOfVec, Positions,
    PostingBookingError, PostingSpec, PriceSpec, TransactionBookingError,
};

pub(crate) struct CategorizedByCurrency<'p, B, P>(
    pub(crate) OrderedMapOfVec<B::Currency, AnnotatedPosting<'p, P, B::Currency>>,
    /// The first posting given the commodity of its account.
    pub(crate) Option<usize>,
)
where
    B: BookingTypes,
    P: PostingSpec<Types = B>;

// See OG Beancount function of the same name
pub(crate) fn categorize_by_currency<'a, 'p, B, P, I>(
    postings: &'_ [&'p P],
    inventory: I,
) -> Result<CategorizedByCurrency<'p, B, P>, BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
    I: Fn(B::Account) -> Option<&'a Positions<B>> + Copy,
{
    let mut currency_groups = OrderedMapOfVec::default();
    let mut auto_postings = HashMap::default();
    let mut unknown = Vec::default();

    let second_auto = categorize_with_auto_postings_and_unknowns(
        postings,
        &mut currency_groups,
        &mut auto_postings,
        &mut unknown,
    );

    // if we have a single unknown posting and all others are of the same currency,
    // infer that for the unknown
    if unknown.len() == 1 && currency_groups.len() == 1 {
        infer_unknown_from_single_currency_group(
            unknown.drain(..).next().unwrap(),
            &mut currency_groups,
        );
    }

    // infer all other unknown postings from account inference
    infer_unknowns_from_account_inference(unknown, inventory, &mut currency_groups)?;

    // every posting is categorized before a second auto posting is objected to
    if let Some(idx) = second_auto {
        return Err(BookingError::Posting(
            idx,
            PostingBookingError::AmbiguousAutoPost,
        ));
    }

    // a posting with a cost or price which names no commodity, with units or without, takes that
    // of its account, and there is none to take unless the account holds exactly one
    let mut held = HashMap::default();
    let mut from_account = None;
    let mut taken = HashMap::<usize, B::Currency>::default();
    for (idx, posting) in postings.iter().enumerate() {
        if posting.currency().is_some() || posting.cost().is_none() && posting.price().is_none() {
            continue;
        }
        let Some(commodity) = account_currency(posting.account(), inventory, &mut held) else {
            return Err(BookingError::Posting(
                idx,
                PostingBookingError::CannotInferAnything,
            ));
        };
        from_account.get_or_insert(idx);
        taken.insert(idx, commodity);
    }
    for annotated in currency_groups.values_mut() {
        if let Some(commodity) = taken.remove(&annotated.idx) {
            annotated.currency = Some(commodity);
        }
    }

    // the groups are booked in the order of the first posting which names the currency of each,
    // or of the first one told it from the lots where none does: those were added last
    currency_groups.sort_groups_by_key(|postings| {
        postings
            .iter()
            .find(|annotated| !annotated.posting.stands_in_for_auto())
            .or(postings.first())
            .map(|first| first.idx)
    });

    categorize_auto_postings(auto_postings, &mut currency_groups)?;

    // inferred postings were added last, but a posting sees what those written before it did
    currency_groups.sort_each_group_by_key(|annotated| annotated.idx);

    Ok(CategorizedByCurrency(currency_groups, from_account))
}

pub(crate) fn categorize_with_auto_postings_and_unknowns<'p, B, P>(
    postings: &[&'p P],
    currency_groups: &mut OrderedMapOfVec<B::Currency, AnnotatedPosting<'p, P, B::Currency>>,
    auto_postings: &mut HashMap<Option<B::Currency>, AnnotatedPosting<'p, P, B::Currency>>,
    unknown: &mut Vec<AnnotatedPosting<'p, P, B::Currency>>,
) -> Option<usize>
where
    B: BookingTypes,
    P: PostingSpec<Types = B> + Debug,
{
    // the first auto posting whose currency group already had one
    let mut second_auto = None;
    for (idx, posting) in postings.iter().enumerate() {
        let annotated = annotate(*posting, idx);

        let bucket = annotated.bucket();

        // one with a cost or price, `{}` too, is no auto posting: it lacks numbers
        if posting.units().is_none()
            && posting.currency().is_none()
            && posting.cost().is_none()
            && posting.price().is_none()
        {
            if auto_postings.contains_key(&bucket) {
                second_auto.get_or_insert(idx);
            } else {
                auto_postings.insert(bucket, annotated);
            }
        } else if let Some(bucket) = bucket {
            currency_groups.push_or_insert(bucket, annotated);
        } else {
            unknown.push(annotated);
        }
    }

    second_auto
}

// annotate a posting along with its index in the list of postings
fn annotate<'p, B, P>(posting: &'p P, idx: usize) -> AnnotatedPosting<'p, P, B::Currency>
where
    B: BookingTypes,
    P: PostingSpec<Types = B> + Debug,
{
    let currency = posting.currency();
    let posting_cost_currency = posting.cost().and_then(|cost_spec| cost_spec.currency());
    let posting_price_currency = posting.price().and_then(|price_spec| price_spec.currency());
    let cost_currency = posting_cost_currency
        .as_ref()
        .cloned()
        .or(posting_price_currency.as_ref().cloned());
    let price_currency = posting_price_currency
        .as_ref()
        .cloned()
        .or(posting_cost_currency);

    AnnotatedPosting {
        posting,
        idx,
        currency,
        cost_currency,
        price_currency,
    }
}

fn infer_unknown_from_single_currency_group<'p, B, P>(
    unknown: AnnotatedPosting<'p, P, B::Currency>,
    currency_groups: &mut OrderedMapOfVec<B::Currency, AnnotatedPosting<'p, P, B::Currency>>,
) where
    B: BookingTypes,
    P: PostingSpec<Types = B> + Debug,
{
    let only_bucket = currency_groups
        .keys()
        .next()
        .as_ref()
        .cloned()
        .unwrap()
        .clone();

    // infer any missing currency from bucket only if there's no cost or price
    let currency = unknown.currency.or(
        if unknown.posting.price().is_none() && unknown.posting.cost().is_none() {
            Some(only_bucket.clone())
        } else {
            None
        },
    );

    let inferred = AnnotatedPosting {
        posting: unknown.posting,
        idx: unknown.idx,
        currency,
        cost_currency: unknown
            .cost_currency
            .as_ref()
            .cloned()
            .or(Some(only_bucket.clone())),
        price_currency: unknown.price_currency.or(Some(only_bucket.clone())),
    };
    currency_groups.push_or_insert(only_bucket.clone(), inferred);
}

pub(crate) fn infer_unknowns_from_account_inference<'a, 'p, B, P, I>(
    unknown: Vec<AnnotatedPosting<'p, P, B::Currency>>,
    inventory: I,
    currency_groups: &mut OrderedMapOfVec<B::Currency, AnnotatedPosting<'p, P, B::Currency>>,
) -> Result<(), BookingError>
where
    B: BookingTypes + 'a,
    P: PostingSpec<Types = B> + Debug,
    I: Fn(B::Account) -> Option<&'a Positions<B>> + Copy,
{
    let mut account_currency_lookup = HashMap::<B::Account, Option<B::Currency>>::default();
    let mut lot_cost_currency_lookup = HashMap::<B::Account, Option<B::Currency>>::default();
    for u in unknown {
        let u_account = u.posting.account();
        // For postings with a cost or price which names no currency (e.g. {} or @ 2), infer the
        // bucket from the cost currency of existing lots rather than the position currency. This
        // places {} reductions in the same group as explicit-cost buys so they can balance.
        // What is held is no currency for a cost or price: where the lots don't say one,
        // nothing does.
        let converted = u.posting.cost().is_some() || u.posting.price().is_some();
        let bucket = if converted && u.cost_currency.is_none() {
            lot_cost_currency(u_account, inventory, &mut lot_cost_currency_lookup)
        } else {
            account_currency(u_account, inventory, &mut account_currency_lookup)
        };
        if let Some(bucket) = bucket {
            currency_groups.push_or_insert(bucket, u);
        } else {
            return Err(BookingError::Posting(
                u.idx,
                crate::PostingBookingError::CannotInferAnything,
            ));
        }
    }
    Ok(())
}
pub(crate) fn categorize_auto_postings<'p, B, P>(
    mut auto_postings: HashMap<Option<B::Currency>, AnnotatedPosting<'p, P, B::Currency>>,
    currency_groups: &mut OrderedMapOfVec<B::Currency, AnnotatedPosting<'p, P, B::Currency>>,
) -> Result<(), BookingError>
where
    B: BookingTypes,
    P: PostingSpec<Types = B> + Debug,
{
    if let Some(auto_posting) = auto_postings.remove(&None) {
        if !auto_postings.is_empty() {
            return Err(BookingError::Posting(
                auto_posting.idx,
                PostingBookingError::AmbiguousAutoPost,
            ));
        }

        // can only have a currency-ambiguous auto-post if there's a single bucket
        let all_buckets = currency_groups.keys().cloned().collect::<Vec<_>>();
        if all_buckets.is_empty() {
            return Err(BookingError::Transaction(
                TransactionBookingError::CannotDetermineCurrencyForBalancing,
            ));
        } else if all_buckets.len() == 1 {
            let sole_bucket = all_buckets.into_iter().next().unwrap();
            currency_groups.push_or_insert(sole_bucket, auto_posting);
        } else {
            return Err(BookingError::Transaction(
                TransactionBookingError::AutoPostMultipleBuckets(
                    all_buckets
                        .into_iter()
                        .map(|cur| cur.to_string())
                        .collect::<Vec<_>>(),
                ),
            ));
        }
    } else {
        // any group these add is booked in the order the postings were written
        let mut auto_postings = auto_postings.into_iter().collect::<Vec<_>>();
        auto_postings.sort_by_key(|(_, auto_posting)| auto_posting.idx);

        for (bucket, auto_posting) in auto_postings {
            let bucket = bucket.unwrap();

            currency_groups.push_or_insert(bucket, auto_posting);
        }
    }

    Ok(())
}

// lookup account currency with memoization
fn account_currency<'a, B, I>(
    account: B::Account,
    inventory: I,
    account_currency: &mut HashMap<B::Account, Option<B::Currency>>,
) -> Option<B::Currency>
where
    B: BookingTypes + 'a,
    I: Fn(B::Account) -> Option<&'a Positions<B>> + Copy,
{
    account_currency.get(&account).cloned().unwrap_or_else(|| {
        let currency = if let Some(positions) = inventory(account.clone()) {
            // a zero of something is nothing held of it
            let currencies = positions
                .iter()
                .filter(|pos| pos.units.sign().is_some())
                .map(|pos| pos.currency.clone())
                .collect::<HashSet<B::Currency>>();

            if currencies.len() == 1 {
                currencies.iter().next().cloned()
            } else {
                None
            }
        } else {
            None
        };

        account_currency.insert(account.clone(), currency.clone());

        currency
    })
}

// lookup unique cost currency of lots in the account, with memoization
fn lot_cost_currency<'a, B, I>(
    account: B::Account,
    inventory: I,
    cache: &mut HashMap<B::Account, Option<B::Currency>>,
) -> Option<B::Currency>
where
    B: BookingTypes + 'a,
    I: Fn(B::Account) -> Option<&'a Positions<B>> + Copy,
{
    cache.get(&account).cloned().unwrap_or_else(|| {
        let currency = if let Some(positions) = inventory(account.clone()) {
            let currencies = positions
                .iter()
                .filter_map(|pos| pos.cost.as_ref().map(|c| c.currency.clone()))
                .collect::<HashSet<B::Currency>>();

            if currencies.len() == 1 {
                currencies.into_iter().next()
            } else {
                None
            }
        } else {
            None
        };

        cache.insert(account, currency.clone());

        currency
    })
}
