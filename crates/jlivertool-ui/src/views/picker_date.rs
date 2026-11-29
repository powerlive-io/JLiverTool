//! Date pickers use Jiff; the API and local statistics still use chrono.
use chrono::{Datelike, NaiveDate};
use jiff::civil::Date;

pub(super) fn picker_date(date: NaiveDate) -> Date {
    Date::new(
        date.year().try_into().expect("picker year fits i16"),
        date.month() as i8,
        date.day() as i8,
    )
    .expect("valid application calendar date")
}

pub(super) fn naive_date(date: Date) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year().into(), date.month() as u32, date.day() as u32)
        .expect("Jiff dates are within chrono's supported range")
}
