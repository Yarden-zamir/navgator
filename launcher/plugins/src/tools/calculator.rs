//! Sums, units and currencies, as soon as they are typed.

use super::{asked, found, hands, item, paste, plain, unknown};
use crate::run;
use fend_core::{Context, ExchangeRateFnV2, ExchangeRateFnV2Options, Interrupt};
use navgator_core::{
    item::{Icon, Item, Tier},
    plugin::{Action, Batch, Cancel, Info, Kind, Plugin, Scan, Sink, Step, Values},
    sync::Held,
};
use std::{
    collections::HashMap,
    error::Error,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ID: &str = "calculator";
const RESULT: &str = "result";
/// Longer sums are for a real calculator.
const LONGEST: usize = 120;
const PATIENCE: Duration = Duration::from_millis(300);
/// The European Central Bank says the rates once a day. The question names
/// nothing of the user, also not the currency.
const RATES: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const FRESH: Duration = Duration::from_secs(6 * 3600);

type Known = Arc<Mutex<Option<(Instant, HashMap<String, f64>)>>>;

#[derive(Default)]
pub struct Calculator {
    rates: Known,
}

struct Clock(Instant, Cancel);

impl Interrupt for Clock {
    fn should_interrupt(&self) -> bool {
        self.0.elapsed() > PATIENCE || self.1.is_cancelled()
    }
}

struct Rates(Known, Cancel);

impl ExchangeRateFnV2 for Rates {
    fn relative_to_base_currency(
        &self,
        currency: &str,
        _: &ExchangeRateFnV2Options,
    ) -> Result<f64, Box<dyn Error + Send + Sync + 'static>> {
        let mut known = self.0.held();
        if known.as_ref().is_none_or(|(at, _)| at.elapsed() > FRESH) {
            let args = ["-sf", "-m", "5", RATES].map(str::to_string);
            let said = run::output("/usr/bin/curl", &args, None, &self.1);
            *known = Some((Instant::now(), read(&said.map_err(|error| error.to_string())?)));
        }
        let rate = known.as_ref().and_then(|(_, rates)| rates.get(currency).copied());
        rate.ok_or_else(|| format!("no rate for {currency}").into())
    }
}

/// `<Cube currency='USD' rate='1.08'/>`, for one euro.
fn read(text: &str) -> HashMap<String, f64> {
    let lines = text.split("currency='").skip(1).filter_map(|part| {
        let (name, rest) = part.split_once('\'')?;
        let rate = rest.split_once("rate='")?.1.split_once('\'')?.0.parse().ok()?;
        Some((name.to_string(), rate))
    });
    lines.chain([("EUR".to_string(), 1.)]).collect()
}

impl Calculator {
    fn solve(&self, text: &str, cancel: &Cancel) -> Option<String> {
        let sum = text.trim();
        let looks = sum.len() <= LONGEST
            && sum.contains(|sign: char| sign.is_ascii_digit())
            && sum.contains(|sign: char| {
                !sign.is_ascii_digit() && !matches!(sign, '.' | ',' | '-' | ':' | '#')
            });
        if !looks {
            return None;
        }
        let mut context = Context::new();
        context.set_exchange_rate_handler_v2(Rates(Arc::clone(&self.rates), cancel.clone()));
        let clock = Clock(Instant::now(), cancel.clone());
        let result = fend_core::evaluate_with_interrupt(sum, &mut context, &clock).ok()?;
        let result = result.get_main_result().trim().to_string();
        let plain = |text: &str| text.split_whitespace().collect::<String>().to_lowercase();
        (!result.is_empty() && plain(&result) != plain(sum)).then_some(result)
    }
}

impl Plugin for Calculator {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Calculator".to_string(),
            about: "Type a sum, such as 12% of 80, 5 ft to cm or 20 USD to EUR (fend; rates of the ECB, asked for when a sum has a currency and kept for 6 h)".to_string(),
            icon: Icon::glyph("\u{f1ec}"),
            source: plain(),
            kinds: vec![Kind::new(RESULT, "Result", "")],
            near: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let text = scan.search.as_deref().map(|text| (asked(text, ID).0, text));
        let result = text.and_then(|(words, text)| {
            let result = self.solve(&words, &sink.cancel)?;
            let result = result.trim_start_matches("approx. ");
            let mut item = item("calculator:result".to_string(), RESULT, result, "\u{f1ec}");
            item.about = Some(words);
            item.facts.insert("holds".to_string(), text.to_string());
            item.tier = Tier::Here;
            // Nothing else says more about a sum.
            item.changed = Some(crate::paths::now());
            Some(item)
        });
        found(result.into_iter().collect(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind == RESULT {
            hands(1000).to_vec()
        } else {
            Vec::new()
        }
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let result = item.map(|item| paste(&item.name, action == "paste"));
        sink.finish(result.ok_or_else(unknown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_has_a_result_and_a_name_has_none() {
        let calculator = Calculator::default();
        let rates = "<Cube currency='USD' rate='1.25'/><Cube currency='GBP' rate='0.8'/>";
        *calculator.rates.held() = Some((Instant::now(), read(rates)));
        let solve = |text: &str| calculator.solve(text, &Cancel::default());
        assert_eq!(solve("12 * (3 + 4)").as_deref(), Some("84"));
        assert_eq!(solve("5 ft to cm").as_deref(), Some("152.4 cm"));
        assert_eq!(solve("10 EUR to USD").as_deref(), Some("12.5 USD"));
        for text in ["2026", "2026-12-30", "mp4", "tide", "#12", "5 days", "v2.1.0"] {
            assert_eq!(solve(text), None, "{text}");
        }
    }
}
