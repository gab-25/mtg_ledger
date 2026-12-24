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
        assert_eq!(Language::ALL.len(), 10);
        assert_eq!(Language::Zhs.label(), "Chinese (S)");
        assert_eq!(Market::ALL.len(), 2);
        assert_eq!(ListingStatus::ToPublish.label(), "To publish");
    }
}
