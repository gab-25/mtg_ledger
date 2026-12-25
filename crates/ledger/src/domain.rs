//! Closed sets of codes shared by the collection, listings and the API, with the labels of the Django models.

macro_rules! code_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => ($code:literal, $label:literal)),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn code(self) -> &'static str {
                match self { $($name::$variant => $code),+ }
            }

            pub fn label(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }

            pub fn from_code(code: &str) -> Option<Self> {
                match code { $($code => Some($name::$variant),)+ _ => None }
            }
        }
    };
}

code_enum!(
    /// Card condition, best first.
    Condition {
        Mint => ("M", "Mint"),
        NearMint => ("NM", "Near Mint"),
        Excellent => ("EX", "Excellent"),
        Good => ("GD", "Good"),
        LightPlayed => ("LP", "Light Played"),
        Played => ("PL", "Played"),
        Poor => ("PO", "Poor"),
    }
);

impl Condition {
    /// 0 for Mint, growing as the condition worsens.
    pub fn grade(self) -> u8 {
        Self::ALL.iter().position(|c| *c == self).unwrap() as u8
    }
}

code_enum!(Language {
    En => ("EN", "English"),
    It => ("IT", "Italian"),
    De => ("DE", "German"),
    Fr => ("FR", "French"),
    Es => ("ES", "Spanish"),
    Pt => ("PT", "Portuguese"),
    Jp => ("JP", "Japanese"),
    Ko => ("KO", "Korean"),
    Zhs => ("ZHS", "Chinese (S)"),
    Ru => ("RU", "Russian"),
});

code_enum!(
    /// A marketplace sold on.
    Market {
        Cardmarket => ("cm", "Cardmarket"),
        CardTrader => ("ct", "CardTrader"),
    }
);

code_enum!(ListingStatus {
    Published => ("published", "Published"),
    ToPublish => ("to_publish", "To publish"),
    Paused => ("paused", "Paused"),
    Error => ("error", "Error"),
    Sold => ("sold", "Sold"),
});

code_enum!(
    /// State of a sale order, as on CardLedger.
    OrderState {
        HubPending => ("hub_pending", "CT Zero pending"),
        Paid => ("paid", "To ship"),
        Sent => ("sent", "Shipped"),
        Arrived => ("arrived", "Arrived"),
        Done => ("done", "Completed"),
        RequestForCancel => ("request_for_cancel", "Cancellation requested"),
        Canceled => ("canceled", "Canceled"),
        Lost => ("lost", "Lost"),
        Closed => ("closed", "Merged (CT Zero)"),
    }
);

impl OrderState {
    /// Left the shop (shipped) on the market.
    pub const SHIPPED_STATES: &'static [OrderState] =
        &[OrderState::Sent, OrderState::Arrived, OrderState::Done];
    pub const DELIVERED_STATES: &'static [OrderState] = &[OrderState::Arrived, OrderState::Done];
    /// Nothing left to do in the shop: shipped, merged into a CT Zero order, or canceled (the stage `shipped`).
    pub const DONE_STATES: &'static [OrderState] = &[
        OrderState::Sent,
        OrderState::Arrived,
        OrderState::Done,
        OrderState::Closed,
        OrderState::Canceled,
    ];
    /// Orders still to be shipped: the only ones with a deadline or that can be packed.
    pub const OPEN_STATES: &'static [OrderState] = &[OrderState::Paid, OrderState::HubPending];

    pub fn is_shipped(self) -> bool {
        Self::SHIPPED_STATES.contains(&self)
    }
    pub fn is_delivered(self) -> bool {
        Self::DELIVERED_STATES.contains(&self)
    }
    pub fn is_open(self) -> bool {
        Self::OPEN_STATES.contains(&self)
    }
}

code_enum!(
    /// State of a scan session.
    ScanStatus {
        Open => ("open", "Open"),
        Saved => ("saved", "Saved"),
    }
);

code_enum!(
    /// What a repricing rule does.
    RuleKind {
        Price => ("price", "Price"),
        Floor => ("floor", "Floor"),
        OverTime => ("over_time", "Over time"),
    }
);

code_enum!(
    /// Markets a repricing rule applies to.
    RuleMarkets {
        All => ("all", "All markets"),
        Cardmarket => ("cm", "Cardmarket"),
        CardTrader => ("ct", "CardTrader"),
    }
);

code_enum!(
    /// The price a repricing rule starts from.
    RuleReference {
        Market => ("market", "Market (lowest offer)"),
        Cost => ("cost", "Cost"),
        OtherMarket => ("other_market", "Price on the other market"),
        Current => ("current", "Current price"),
    }
);

code_enum!(
    /// What started a repricing run.
    RunTrigger {
        Manual => ("manual", "Run now"),
        Sync => ("sync", "Before a sync"),
        Adhoc => ("adhoc", "Ad-hoc reprice"),
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_codes_labels_and_grades() {
        assert_eq!(Condition::from_code("LP"), Some(Condition::LightPlayed));
        assert_eq!(Condition::LightPlayed.label(), "Light Played");
        assert_eq!(Condition::from_code("nm"), None);
        assert_eq!(Condition::Mint.grade(), 0);
        assert_eq!(Condition::Poor.grade(), 6);
        let codes: Vec<_> = Condition::ALL.iter().map(|c| c.code()).collect();
        assert_eq!(codes, ["M", "NM", "EX", "GD", "LP", "PL", "PO"]);
    }

    #[test]
    fn every_code_round_trips() {
        for c in Condition::ALL {
            assert_eq!(Condition::from_code(c.code()), Some(*c));
        }
        for l in Language::ALL {
            assert_eq!(Language::from_code(l.code()), Some(*l));
        }
        for m in Market::ALL {
            assert_eq!(Market::from_code(m.code()), Some(*m));
        }
        for s in ListingStatus::ALL {
            assert_eq!(ListingStatus::from_code(s.code()), Some(*s));
        }
        for s in ScanStatus::ALL {
            assert_eq!(ScanStatus::from_code(s.code()), Some(*s));
        }
        assert_eq!(ScanStatus::Saved.label(), "Saved");
        assert_eq!(Language::ALL.len(), 10);
        assert_eq!(Language::Zhs.label(), "Chinese (S)");
        assert_eq!(Market::ALL.len(), 2);
        assert_eq!(ListingStatus::ToPublish.label(), "To publish");
    }

    #[test]
    fn order_state_codes_and_lists() {
        assert_eq!(
            OrderState::from_code("request_for_cancel"),
            Some(OrderState::RequestForCancel)
        );
        assert_eq!(OrderState::Paid.label(), "To ship");
        assert_eq!(OrderState::Closed.label(), "Merged (CT Zero)");
        assert!(OrderState::Done.is_shipped() && OrderState::Done.is_delivered());
        assert!(OrderState::Sent.is_shipped() && !OrderState::Sent.is_delivered());
        assert_eq!(OrderState::DONE_STATES.len(), 5);
        assert!(OrderState::HubPending.is_open() && !OrderState::Sent.is_open());
        assert_eq!(OrderState::ALL.len(), 9);
    }

    #[test]
    fn repricing_enums_codes_and_labels() {
        assert_eq!(RuleKind::from_code("over_time"), Some(RuleKind::OverTime));
        assert_eq!(RuleKind::OverTime.label(), "Over time");
        assert_eq!(RuleMarkets::from_code("all"), Some(RuleMarkets::All));
        assert_eq!(
            RuleReference::OtherMarket.label(),
            "Price on the other market"
        );
        assert_eq!(RunTrigger::from_code("sync"), Some(RunTrigger::Sync));
        assert_eq!(RunTrigger::Adhoc.label(), "Ad-hoc reprice");
        assert_eq!(RuleReference::from_code("nope"), None);
    }
}
