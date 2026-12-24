use hashbrown::HashMap;
use std::{fmt::Debug, hash::Hash};

use super::{
    BookingTypes, CostSpec, Interpolated, Number, PostingSpec, PriceSpec, Tolerance,
    TransactionBookingError,
};

/// Values grouped by key, iterated in the order in which each key was first added.
///
/// The order decides which error a transaction gets, so it must not depend on hashing.
#[derive(Debug)]
pub(crate) struct OrderedMapOfVec<K, V> {
    groups: Vec<(K, Vec<V>)>,
    // position of each key in `groups`
    index: HashMap<K, usize>,
}

impl<K, V> OrderedMapOfVec<K, V> {
    pub(crate) fn push_or_insert(&mut self, k: K, v: V)
    where
        K: Eq + Hash + Clone,
    {
        if let Some(&i) = self.index.get(&k) {
            self.groups[i].1.push(v);
        } else {
            self.index.insert(k.clone(), self.groups.len());
            self.groups.push((k, vec![v]));
        }
    }

    /// Reorder the values within each group; the groups keep their order.
    pub(crate) fn sort_each_group_by_key<S: Ord>(&mut self, mut key: impl FnMut(&V) -> S) {
        for (_, values) in &mut self.groups {
            values.sort_by_key(&mut key);
        }
    }

    /// Reorder the groups.
    pub(crate) fn sort_groups_by_key<S: Ord>(&mut self, mut key: impl FnMut(&[V]) -> S)
    where
        K: Eq + Hash + Clone,
    {
        self.groups.sort_by_key(|(_, values)| key(values));
        for (i, (k, _)) in self.groups.iter().enumerate() {
            self.index.insert(k.clone(), i);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.groups.len()
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.groups.iter().map(|(k, _)| k)
    }
}

impl<K, V> Default for OrderedMapOfVec<K, V> {
    fn default() -> Self {
        Self {
            groups: Default::default(),
            index: Default::default(),
        }
    }
}

impl<K, V> IntoIterator for OrderedMapOfVec<K, V> {
    type Item = (K, Vec<V>);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.groups.into_iter()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AnnotatedPosting<'p, P, C>
where
    C: Clone,
{
    pub(crate) posting: &'p P,
    pub(crate) idx: usize,
    pub(crate) currency: Option<C>,
    pub(crate) cost_currency: Option<C>,
    pub(crate) price_currency: Option<C>,
}

impl<'p, P, C> AnnotatedPosting<'p, P, C>
where
    P: PostingSpec,
    C: Clone,
{
    // the bucket is the currency used for balancing weights during inference, not the currency booked to
    pub(crate) fn bucket(&self) -> Option<C>
    where
        C: Clone,
    {
        self.cost_currency
            .as_ref()
            .cloned()
            .or(self.price_currency.as_ref().cloned())
            .or_else(|| {
                // use the posting currency as the bucket only if there's neither cost nor price
                if self.posting.cost().is_none() && self.posting.price().is_none() {
                    self.currency.as_ref().cloned()
                } else {
                    None
                }
            })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum BookedOrUnbookedPosting<'p, B, P>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
{
    Booked(Interpolated<'p, B, P>),
    Unbooked(AnnotatedPosting<'p, P, B::Currency>),
}

impl<'p, B, P> BookedOrUnbookedPosting<'p, B, P>
where
    B: BookingTypes,
    P: PostingSpec<Types = B>,
{
    pub(crate) fn idx(&self) -> usize {
        match self {
            BookedOrUnbookedPosting::Booked(booked) => booked.idx,
            BookedOrUnbookedPosting::Unbooked(unbooked) => unbooked.idx,
        }
    }

    /// Whether a posting yet to be booked has a cost or price.
    pub(crate) fn is_converted(&self) -> bool {
        match self {
            BookedOrUnbookedPosting::Booked(_) => false,
            BookedOrUnbookedPosting::Unbooked(unbooked) => {
                unbooked.posting.cost().is_some() || unbooked.posting.price().is_some()
            }
        }
    }

    /// Whether what a posting yet to be booked leaves out is its cost: it has its units.
    pub(crate) fn lacks_cost(&self) -> bool {
        match self {
            BookedOrUnbookedPosting::Booked(_) => false,
            BookedOrUnbookedPosting::Unbooked(unbooked) => {
                let p = unbooked.posting;
                p.units().is_some() && p.cost().is_some()
            }
        }
    }

    /// Whether a posting yet to be booked leaves out both its units and the number of its cost
    /// or price, so that no weight could give the two.
    pub(crate) fn lacks_two_numbers(&self) -> bool {
        let BookedOrUnbookedPosting::Unbooked(unbooked) = self else {
            return false;
        };
        let p = unbooked.posting;
        let no_number = if let Some(cost) = p.cost() {
            cost.per_unit().is_none() && cost.total().is_none()
        } else if let Some(price) = p.price() {
            price.per_unit().is_none() && price.total().is_none()
        } else {
            false
        };
        p.units().is_none() && no_number
    }

    // determine the weight of a posting
    // https://beancount.github.io/docs/beancount_language_syntax.html#balancing-rule-the-weight-of-postings
    pub(crate) fn weight<T>(
        &self,
        tolerance: &T,
    ) -> Result<Option<B::Number>, TransactionBookingError>
    where
        T: Tolerance<Types = B>,
    {
        use BookedOrUnbookedPosting::*;
        let product = |units, per_unit| {
            tolerance
                .weight(units, per_unit)
                .ok_or(TransactionBookingError::Overflow)
        };

        Ok(match self {
            Booked(booked) => {
                if let Some(costs) = &booked.cost {
                    let weight =
                        costs
                            .adjustments
                            .iter()
                            .try_fold(B::Number::zero(), |sum, adj| {
                                sum.checked_add(product(adj.units, adj.per_unit)?)
                                    .ok_or(TransactionBookingError::Overflow)
                            })?;
                    Some(weight)
                } else {
                    Some(booked.units)
                }
            }
            Unbooked(unbooked) => {
                let p = &unbooked.posting;

                if let Some(cost_spec) = p.cost() {
                    match (cost_spec.total(), cost_spec.per_unit(), p.units()) {
                        (Some(cost_total), _, _) => Some(cost_total),
                        (None, Some(cost_per_unit), Some(units)) => {
                            Some(product(units, cost_per_unit)?)
                        }
                        _ => None,
                    }
                } else if let Some(price_spec) = p.price() {
                    match (price_spec.total(), price_spec.per_unit(), p.units()) {
                        (Some(price_total), _, _) => Some(price_total),
                        (None, Some(price_per_unit), Some(units)) => {
                            Some(product(units, price_per_unit)?)
                        }
                        _ => None,
                    }
                } else {
                    p.units()
                }
            }
        })
    }
}
