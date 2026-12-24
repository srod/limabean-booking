use std::{
    error::Error,
    fmt::{Debug, Display},
};

use super::Booking;

/// A booking error, either for an individual posting or for the transaction as a whole.
#[derive(PartialEq, Eq, Clone, Debug)]
pub enum BookingError {
    Transaction(TransactionBookingError),
    Posting(usize, PostingBookingError),
}

impl From<TransactionBookingError> for BookingError {
    fn from(e: TransactionBookingError) -> Self {
        BookingError::Transaction(e)
    }
}

impl Display for BookingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use BookingError::*;

        match self {
            Transaction(e) => write!(f, "{e}"),
            Posting(idx, e) => write!(f, "posting {idx} {e}"),
        }
    }
}

/// A booking error for the transaction as a whole.
#[derive(PartialEq, Eq, Clone, Debug)]
pub enum TransactionBookingError {
    UnsupportedBookingMethod(Booking, String),
    TooManyMissingNumbers,
    Unbalanced(String),
    CannotDetermineCurrencyForBalancing,
    AutoPostMultipleBuckets(Vec<String>),
    Overflow,
}

impl Display for TransactionBookingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use TransactionBookingError::*;

        match self {
            UnsupportedBookingMethod(booking, account) => {
                write!(f, "unsupported booking method {booking} for {account}")
            }
            TooManyMissingNumbers => f.write_str("too many missing numbers for interpolation"),
            Unbalanced(residual) => write!(f, "unbalanced transaction with residual {residual}"),
            CannotDetermineCurrencyForBalancing => {
                f.write_str("can't determine currency for balancing transaction")
            }
            AutoPostMultipleBuckets(buckets) => write!(
                f,
                "can't have auto-post with multiple currencies {}",
                buckets.join(","),
            ),
            Overflow => f.write_str("arithmetic overflow, number too large"),
        }
    }
}

impl Error for TransactionBookingError {}

/// A booking error for an individual posting.
#[derive(PartialEq, Eq, Clone, Debug)]
pub enum PostingBookingError {
    AmbiguousAutoPost,
    AmbiguousMatches,
    /// Nothing in the transaction says which of the lots' cost currencies is meant.
    MultipleCostCurrenciesMatch,
    CannotInferUnits,
    CannotInferCurrency,
    CannotInferAnything,
    /// The first posting of a currency group which lacks a number, where more is left out than
    /// balancing gives.
    TooManyMissingNumbers,
    CannotInferPricePerUnit,
    CannotInferPriceCurrency,
    CannotInferPrice,
    NotEnoughLotsToReduce,
    NoPositionMatches,
    InferredNegativeCostPerUnit,
    InferredNegativePricePerUnit,
}

impl Display for PostingBookingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use PostingBookingError::*;

        match self {
            AmbiguousAutoPost => f.write_str("ambiguous auto-post"),
            AmbiguousMatches => f.write_str("ambiguous matches"),
            MultipleCostCurrenciesMatch => {
                f.write_str("multiple currencies in cost spec matches against inventory")
            }
            CannotInferUnits => f.write_str("cannot infer units"),
            CannotInferCurrency => f.write_str("cannot infer currency"),
            CannotInferAnything => f.write_str("cannot infer anything"),
            TooManyMissingNumbers => f.write_str("too many missing numbers for interpolation"),
            CannotInferPricePerUnit => f.write_str("cannot infer price per-unit"),
            CannotInferPriceCurrency => f.write_str("cannot infer price currency"),
            CannotInferPrice => f.write_str("cannot infer price"),
            NotEnoughLotsToReduce => f.write_str("not enough lots to reduce"),
            NoPositionMatches => f.write_str("no position matches"),
            InferredNegativeCostPerUnit => f.write_str("inferred negative cost per-unit"),
            InferredNegativePricePerUnit => f.write_str("inferred negative price per-unit"),
        }
    }
}
