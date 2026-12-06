//! The wardrobe's groups and styles: each clothing item of the live catalog
//! ([`super::feed::ClothingCatalog`]) sorted into what it is worn as (tops,
//! bottoms, shoes, ...) and what it looks like (sport, casual, formal, ...),
//! from the title's own category label first and the item's name after.
//!
//! The title's wardrobe tree names categories in plain words ("T-Shirts",
//! "Sneakers", "Short Nails"); the words are matched here, whole words or
//! word starts (plurals), in an order that settles the overlaps ("hoodie"
//! is a top before "hood" is headwear, "dress shirt" a top before "dress"
//! is a full-body piece, "short nails" makeup before "shorts" are bottoms).

/// What an item is worn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WearGroup {
    Tops,
    Outerwear,
    Bottoms,
    FullBody,
    Shoes,
    Headwear,
    Eyewear,
    Jewelry,
    Bags,
    Accessories,
    Hair,
    Beard,
    Makeup,
    Tattoos,
    Phone,
    Outfits,
    #[default]
    Other,
}

impl WearGroup {
    /// In the order the wardrobe shows them.
    pub const ALL: [WearGroup; 17] = [
        WearGroup::Outfits,
        WearGroup::Tops,
        WearGroup::Outerwear,
        WearGroup::Bottoms,
        WearGroup::FullBody,
        WearGroup::Shoes,
        WearGroup::Headwear,
        WearGroup::Eyewear,
        WearGroup::Jewelry,
        WearGroup::Bags,
        WearGroup::Accessories,
        WearGroup::Hair,
        WearGroup::Beard,
        WearGroup::Makeup,
        WearGroup::Tattoos,
        WearGroup::Phone,
        WearGroup::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WearGroup::Tops => "Tops",
            WearGroup::Outerwear => "Jackets & coats",
            WearGroup::Bottoms => "Bottoms",
            WearGroup::FullBody => "Dresses & one-piece",
            WearGroup::Shoes => "Shoes & socks",
            WearGroup::Headwear => "Headwear",
            WearGroup::Eyewear => "Eyewear",
            WearGroup::Jewelry => "Jewelry & watches",
            WearGroup::Bags => "Bags",
            WearGroup::Accessories => "Accessories",
            WearGroup::Hair => "Hair",
            WearGroup::Beard => "Beard",
            WearGroup::Makeup => "Makeup & nails",
            WearGroup::Tattoos => "Tattoos",
            WearGroup::Phone => "Phone cases",
            WearGroup::Outfits => "Outfits",
            WearGroup::Other => "Other",
        }
    }

    /// Whether a look (sport, formal, ...) means something for it.
    pub fn has_styles(self) -> bool {
        !matches!(self, WearGroup::Hair | WearGroup::Beard | WearGroup::Makeup | WearGroup::Tattoos | WearGroup::Phone)
    }
}

/// What an item looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WearStyle {
    #[default]
    Casual,
    Sport,
    Formal,
    Street,
    Beach,
    Work,
    Party,
}

impl WearStyle {
    pub const ALL: [WearStyle; 7] = [
        WearStyle::Casual,
        WearStyle::Sport,
        WearStyle::Formal,
        WearStyle::Street,
        WearStyle::Beach,
        WearStyle::Work,
        WearStyle::Party,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WearStyle::Casual => "Casual",
            WearStyle::Sport => "Sport",
            WearStyle::Formal => "Formal",
            WearStyle::Street => "Street",
            WearStyle::Beach => "Beach & swim",
            WearStyle::Work => "Work & utility",
            WearStyle::Party => "Party & night",
        }
    }
}

/// A rule's words: `=word` a whole word, `word` a word start (so plurals
/// match), `a b` (with a space) a phrase anywhere in the text.
type Rule<T> = (T, &'static [&'static str]);

const GROUP_RULES: &[Rule<WearGroup>] = &[
    // The phone's cases are in the catalog too ("Camo Phone Case").
    (WearGroup::Phone, &["phone"]),
    (WearGroup::Makeup, &[
        "nail", "makeup", "make up", "make-up", "lipstick", "=lip", "=lips", "lip ", "gloss", "eyeliner", "eye liner",
        "eyeshadow", "eye shadow", "blush", "mascara", "lash", "foundation", "contour", "cosmetic", "face paint",
        "polish", "bronzer", "highlighter", "concealer", "french tip",
    ]),
    (WearGroup::Tattoos, &["tattoo", "=ink", "memento"]),
    // Before hair: "Facial Hair Color".
    (WearGroup::Beard, &[
        "beard", "mustache", "moustache", "goatee", "stubble", "sideburn", "facial hair", "mutton chop",
        "chin puff", "chin patch", "=garibaldi", "clock shadow", "soul patch", "=van dyke", "chin strap",
    ]),
    (WearGroup::Hair, &[
        "hair", "eyebrow", "=brow", "=brows",
        "braid", "ponytail", "=bun", "=buns", "=wig", "dreadlock", "=locs", "cornrow", "=afro", "mohawk", "buzz cut",
        "=fade", "shave",
        // Colors and cuts the barber names alone ("Balayage Blonde", "Faux Hawk");
        // colors that name cloth too ("Jet Black") are left to [`settle_by_slot`].
        "blonde", "brunette", "balayage", "faux hawk", "skullet",
        "slick back", "slicked back", "=lob", "pixie cut", "undercut", "mullet", "side part", "caesar", "=bob",
        "pompadour", "quiff", "crew cut", "=curls", "=perm", "=bangs", "=updo", "=waves", "cornrows",
    ]),
    (WearGroup::Eyewear, &["glasses", "sunglass", "eyewear", "shades", "goggle", "spectacle", "aviator"]),
    (WearGroup::Jewelry, &[
        "jewel", "earring", "necklace", "=chain", "=chains", "pendant", "bracelet", "bangle", "anklet", "=ring",
        "=rings", "watch", "piercing", "=stud", "=studs", "=hoop", "=hoops", "=grill", "=grills", "=grillz",
        "locket", "choker",
    ]),
    (WearGroup::Bags, &["=bag", "=bags", "backpack", "purse", "handbag", "=tote", "clutch", "satchel", "fanny", "duffel", "messenger"]),
    // Tops that name a thing of another group first.
    (WearGroup::Tops, &[
        "hoodie", "dress shirt", "sweatshirt", "t-shirt", "tshirt", "=tee", "=tees", "tank top", "crop top", "tube top",
        "bikini top", "cap sleeve",
    ]),
    (WearGroup::Bottoms, &["bikini bottom", "swim short", "board short", "boardshort"]),
    (WearGroup::Headwear, &[
        "=hat", "=hats", "=cap", "=caps", "beanie", "helmet", "bandana", "durag", "du-rag", "headband", "=visor",
        "beret", "fedora", "headwear", "headscarf", "head scarf", "turban", "balaclava", "=hood", "snapback",
        "bonnet", "headpiece",
    ]),
    (WearGroup::Shoes, &[
        "shoe", "sneaker", "=boot", "=boots", "heels", "=heel", "sandal", "loafer", "trainers", "slipper", "flip flop",
        "flip-flop", "=slides", "=pumps", "=flats", "=mules", "=clog", "=clogs", "footwear", "=kicks", "brogue",
        "=derby", "=derbies", "espadrille", "moccasin", "stiletto", "=wedges", "high top", "high-top", "=socks",
        "=sock", "oxfords",
    ]),
    (WearGroup::FullBody, &[
        "=dress", "=dresses", "jumpsuit", "romper", "overall", "coverall", "onesie", "swimsuit", "one-piece",
        "one piece", "=gown", "=gowns", "playsuit", "=suit", "=suits", "tuxedo", "uniform", "wetsuit", "boilersuit",
        "full body",
    ]),
    (WearGroup::Outerwear, &[
        "jacket", "=coat", "=coats", "parka", "bomber", "windbreaker", "blazer", "cardigan", "puffer", "fleece",
        "poncho", "trench", "gilet", "overshirt", "shacket", "anorak", "raincoat", "overcoat", "peacoat", "=vest",
        "=vests", "outerwear", "=cape", "kimono",
    ]),
    (WearGroup::Bottoms, &[
        "=pant", "=pants", "trouser", "=jean", "=jeans", "=denim", "=shorts", "skirt", "legging", "jogger", "chino",
        "sweatpant", "slack", "capri", "culotte", "bottoms", "=cargos", "skort", "=trunks", "=briefs", "=boxers",
        "=lower",
    ]),
    (WearGroup::Tops, &[
        "shirt", "=top", "=tops", "=tank", "=tanks", "blouse", "=polo", "=polos", "sweater", "pullover", "=crop",
        "=cami", "camisole", "bodysuit", "jersey", "halter", "corset", "bustier", "turtleneck", "henley",
        "button up", "button-up", "button down", "=bra", "=bras", "bralette", "=upper", "=torso", "tunic",
        "=jumper", "=knit", "=knits", "longsleeve", "long sleeve", "short sleeve",
    ]),
    (WearGroup::Accessories, &[
        "glove", "=belt", "=belts", "scarf", "scarves", "=tie", "=ties", "bow tie", "bowtie", "suspender",
        "wristband", "=mask", "=masks", "accessor", "umbrella", "=badge", "lanyard", "keychain", "holster",
        "=sash", "earmuff", "=mitt", "=mitts",
    ]),
];

/// Names tried once every group's words missed both the category and the
/// name: the tattoo parlor's shadings named alone ("Colored (49)") and its
/// patchwork sheets. Last, so clothes that name them ("Patchwork Jeans")
/// stay clothes; never the category ("Colored Combos" is the barber's).
const LAST_RULES: &[Rule<WearGroup>] = &[(WearGroup::Tattoos, &["=outline", "=shaded", "=colored", "patchwork"])];

const STYLE_RULES: &[Rule<WearStyle>] = &[
    (WearStyle::Beach, &[
        "swim", "bikini", "=trunks", "beach", "flip flop", "flip-flop", "sarong", "hawaiian", "aloha", "board short",
        "boardshort", "=slides", "sun hat", "resort", "tropical", "surf",
    ]),
    (WearStyle::Sport, &[
        "sport", "athletic", "athleisure", "=track", "tracksuit", "=gym", "running", "=runner", "=runners", "jersey",
        "training", "basketball", "football", "soccer", "baseball", "tennis", "golf", "yoga", "legging",
        "sweatpant", "jogger", "cycling", "=bike", "compression", "workout", "fitness", "racing",
        "=moto", "motocross", "trainers", "sweatband", "=active", "activewear", "performance", "marathon",
        "=team", "varsity", "hockey", "boxing", "=mma",
    ]),
    (WearStyle::Formal, &[
        "=suit", "=suits", "blazer", "tuxedo", "=tux", "formal", "dress shirt", "oxford", "loafer", "heels",
        "=heel", "=pumps", "=tie", "=ties", "bow tie", "bowtie", "cocktail", "=gown", "=gowns", "evening",
        "waistcoat", "=silk", "satin", "=derby", "brogue", "pencil", "tailored", "=slacks", "trench", "peacoat",
        "overcoat", "cufflink", "=pearl", "=pearls", "stiletto", "business", "office", "=chic", "elegant",
    ]),
    (WearStyle::Work, &[
        "=work", "workwear", "=cargo", "=cargos", "utility", "overall", "coverall", "hi-vis", "hi vis", "high vis",
        "safety", "construction", "uniform", "scrubs", "mechanic", "=canvas", "=apron", "tactical", "=duck",
        "boilersuit", "hard hat", "=steel", "toe cap", "carpenter", "plaid flannel", "=flannel",
        "camo", "camouflage", "military", "combat", "police", "security", "=chore",
    ]),
    (WearStyle::Party, &[
        "sequin", "glitter", "party", "=club", "clubwear", "metallic", "latex", "=mesh", "=neon", "=rave",
        "sparkl", "rhinestone", "=glam", "disco", "=vinyl", "=sheer", "=lace", "=bodycon", "=corset", "=fishnet",
        "=velvet", "holographic",
    ]),
    (WearStyle::Street, &[
        "graphic", "oversized", "=baggy", "street", "bandana", "snapback", "durag", "du-rag", "distressed",
        "ripped", "=skate", "skater", "grunge", "=punk", "hip hop", "hip-hop", "=retro", "=vintage", "=logo",
        "tie-dye", "tie dye", "airbrush", "=grill", "=grills", "=grillz", "=drip", "=trap", "=urban", "puffer",
        "bomber", "=cuban", "high top", "high-top", "trucker", "biker",
    ]),
];

/// The text in lower case, letters and digits kept, the rest single spaces,
/// padded with a space at each end.
fn normalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    let mut space = true;
    for c in text.chars() {
        if c.is_alphanumeric() || c == '-' {
            out.extend(c.to_lowercase());
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    if !space {
        out.push(' ');
    }
    out
}

/// Whether the normalized `text` has `word` (see [`Rule`]).
fn has(text: &str, word: &str) -> bool {
    if let Some(whole) = word.strip_prefix('=') {
        return text.split(' ').any(|w| w == whole);
    }
    if word.contains(' ') {
        return text.contains(word);
    }
    // A word start: after a space or a hyphen.
    text.match_indices(word).any(|(at, _)| at > 0 && matches!(text.as_bytes()[at - 1], b' ' | b'-'))
}

fn first<T: Copy>(rules: &[Rule<T>], text: &str) -> Option<T> {
    rules.iter().find(|(_, words)| words.iter().any(|w| has(text, w))).map(|(t, _)| *t)
}

/// The group of an item from its category label and name (`Other` if
/// neither says).
pub fn group_of(category: &str, name: &str, is_outfit: bool) -> WearGroup {
    if is_outfit {
        return WearGroup::Outfits;
    }
    let name = normalized(name);
    first(GROUP_RULES, &normalized(category))
        .or_else(|| first(GROUP_RULES, &name))
        .or_else(|| first(LAST_RULES, &name))
        .unwrap_or_default()
}

/// The style of an item: its name says it before its category does
/// (`Casual` if neither does).
pub fn style_of(category: &str, name: &str) -> WearStyle {
    first(STYLE_RULES, &normalized(name))
        .or_else(|| first(STYLE_RULES, &normalized(category)))
        .unwrap_or_default()
}

/// Items (`(slot, group)`, the slot the title's category hash) the words
/// left in `Other` take the group most of their slot's items are in: a slot
/// holds one kind of piece ("Jet Black" beside the "Balayage Blonde" of the
/// hair colors, "Against All Odds" beside other tattoos). Only where that
/// is clear: three items placed at least, two thirds of them in the group.
/// How many moved.
pub fn settle_by_slot(items: &mut [(u32, WearGroup)]) -> usize {
    use std::collections::HashMap;
    let mut votes: HashMap<u32, HashMap<WearGroup, usize>> = HashMap::new();
    for &(slot, group) in items.iter() {
        if slot != 0 && !matches!(group, WearGroup::Other | WearGroup::Outfits) {
            *votes.entry(slot).or_default().entry(group).or_default() += 1;
        }
    }
    let winners: HashMap<u32, WearGroup> = votes
        .into_iter()
        .filter_map(|(slot, counts)| {
            let placed: usize = counts.values().sum();
            let (&group, &n) = counts.iter().max_by_key(|&(g, n)| (*n, std::cmp::Reverse(*g)))?;
            (placed >= 3 && n * 3 >= placed * 2).then_some((slot, group))
        })
        .collect();
    let mut moved = 0;
    for (slot, group) in items.iter_mut() {
        if *group == WearGroup::Other
            && let Some(&winner) = winners.get(slot)
        {
            *group = winner;
            moved += 1;
        }
    }
    moved
}

/// The group of an item neither its words nor its slot placed, by its
/// category alone: the shops' tiers ("Award", "Signature", "Special",
/// "Standard") hold the barber's and the jeweler's pieces too, but those
/// name what they are; what is left there is the tattoo parlor's designs
/// ("Circles of Hell Demon Boss", "Within Us").
pub fn by_tier(category: &str) -> Option<WearGroup> {
    matches!(category.trim(), "Award" | "Signature" | "Special" | "Standard").then_some(WearGroup::Tattoos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_go_to_their_groups() {
        let cases = [
            ("T-Shirts", "Plain White", WearGroup::Tops),
            ("Hoodies", "Grey Zip", WearGroup::Tops),
            ("Dress Shirts", "Blue Oxford", WearGroup::Tops),
            ("Jackets", "Denim", WearGroup::Outerwear),
            ("Jeans", "Bootcut Blue", WearGroup::Bottoms),
            ("Shorts", "Khaki", WearGroup::Bottoms),
            ("Skirts", "Pleated Mini", WearGroup::Bottoms),
            ("Dresses", "Floral Sundress", WearGroup::FullBody),
            ("Sneakers", "White Low", WearGroup::Shoes),
            ("Boots", "Chelsea", WearGroup::Shoes),
            ("Hats", "Bucket", WearGroup::Headwear),
            ("Caps", "Snapback Red", WearGroup::Headwear),
            ("Glasses", "Aviator", WearGroup::Eyewear),
            ("Earrings", "Gold Hoops", WearGroup::Jewelry),
            ("Watches", "Steel", WearGroup::Jewelry),
            ("Bags", "Leather Tote", WearGroup::Bags),
            ("Short Nails", "Chrome Fawn", WearGroup::Makeup),
            ("Long Nails", "Silver Lines", WearGroup::Makeup),
            ("Lipstick", "Cherry", WearGroup::Makeup),
            ("Hairstyles", "Long Braids", WearGroup::Hair),
            ("Facial Hair", "Full Beard", WearGroup::Beard),
            ("Signature", "Chevron Beardstache", WearGroup::Beard),
            ("Standard", "5 O'Clock Shadow", WearGroup::Beard),
            ("Facial Hair Color", "Blonde Ash", WearGroup::Beard),
            ("Eyebrow", "Right Brow Bar", WearGroup::Hair),
            ("Tattoos", "Rose", WearGroup::Tattoos),
            ("Gloves", "Leather", WearGroup::Accessories),
            ("Belts", "Western", WearGroup::Accessories),
        ];
        for (category, name, want) in cases {
            assert_eq!(group_of(category, name, false), want, "{category} / {name}");
        }
    }

    #[test]
    fn the_name_decides_when_the_category_does_not() {
        assert_eq!(group_of("Slot 0x1234", "Black Hoodie", false), WearGroup::Tops);
        assert_eq!(group_of("Other", "Cargo Pants", false), WearGroup::Bottoms);
        assert_eq!(group_of("", "Ringer Tee", false), WearGroup::Tops);
        assert_eq!(group_of("", "Capri Pants", false), WearGroup::Bottoms);
        assert_eq!(group_of("Signature", "Peach Nude", true), WearGroup::Outfits);
        assert_eq!(group_of("Misc", "Thing", false), WearGroup::Other);
        // What the live catalog holds beside clothes (2026-12-05 dump).
        assert_eq!(group_of("Camo", "Camo Phone Case (3)", false), WearGroup::Phone);
        assert_eq!(group_of("Colored Combos", "Pink Beams Faux Hawk", false), WearGroup::Hair);
        assert_eq!(group_of("Standard", "Caesar Cut", false), WearGroup::Hair);
        assert_eq!(group_of("Slot 0x435c1aa9", "Balayage Blonde", false), WearGroup::Hair);
        assert_eq!(group_of("Slot 0xb7f3eca1", "Zebra French Tips", false), WearGroup::Makeup);
        assert_eq!(group_of("Mementos", "Hold Fast", false), WearGroup::Tattoos);
        assert_eq!(group_of("Standard", "Colored (49)", false), WearGroup::Tattoos);
        assert_eq!(group_of("Butterfly Dagger", "Outline", false), WearGroup::Tattoos);
        assert_eq!(group_of("Signature", "Dangerous Love Patchwork", false), WearGroup::Tattoos);
        // Clothes that name a tattoo's shading stay clothes.
        assert_eq!(group_of("Signature", "Patchwork Jeans", false), WearGroup::Bottoms);
        assert_eq!(group_of("", "Shaded Aviators", false), WearGroup::Eyewear);
        assert_ne!(group_of("Colored Combos", "Pink Beams", false), WearGroup::Tattoos);
    }

    #[test]
    fn a_tier_alone_holds_the_tattoo_designs() {
        assert_eq!(group_of("Award", "Circles of Hell Demon Boss", false), WearGroup::Other);
        assert_eq!(by_tier("Award"), Some(WearGroup::Tattoos));
        assert_eq!(by_tier("Signature"), Some(WearGroup::Tattoos));
        assert_eq!(by_tier("Slot 0x01fe84ee"), None);
        assert_eq!(by_tier("T-Shirts"), None);
    }

    #[test]
    fn a_slot_settles_what_the_words_left() {
        let mut items = [
            (7, WearGroup::Hair),
            (7, WearGroup::Hair),
            (7, WearGroup::Hair),
            (7, WearGroup::Other),
            // Too few placed to tell.
            (8, WearGroup::Tattoos),
            (8, WearGroup::Other),
            // Split: no clear group.
            (9, WearGroup::Tops),
            (9, WearGroup::Bottoms),
            (9, WearGroup::Tops),
            (9, WearGroup::Bottoms),
            (9, WearGroup::Other),
            // No slot.
            (0, WearGroup::Other),
        ];
        assert_eq!(settle_by_slot(&mut items), 1);
        assert_eq!(items[3].1, WearGroup::Hair);
        assert_eq!(items[5].1, WearGroup::Other);
        assert_eq!(items[10].1, WearGroup::Other);
        assert_eq!(items[11].1, WearGroup::Other);
    }

    #[test]
    fn styles_come_from_the_words() {
        assert_eq!(style_of("Leggings", "Black"), WearStyle::Sport);
        assert_eq!(style_of("T-Shirts", "Team Jersey"), WearStyle::Sport);
        assert_eq!(style_of("Jackets", "Tailored Blazer"), WearStyle::Formal);
        assert_eq!(style_of("Swimwear", "Red"), WearStyle::Beach);
        assert_eq!(style_of("Pants", "Cargo Utility"), WearStyle::Work);
        assert_eq!(style_of("Dresses", "Sequin Mini"), WearStyle::Party);
        assert_eq!(style_of("T-Shirts", "Oversized Graphic"), WearStyle::Street);
        assert_eq!(style_of("T-Shirts", "Plain White"), WearStyle::Casual);
    }

    #[test]
    fn words_match_whole_or_at_their_start() {
        let t = normalized("Bootcut Jeans");
        assert!(!has(&t, "=boot"));
        assert!(has(&t, "=jeans"));
        assert!(has(&normalized("T-Shirts"), "shirt"));
        assert!(!has(&normalized("Escape Hatch"), "=cape"));
        assert!(!has(&normalized("Capri"), "=cap"));
    }
}
