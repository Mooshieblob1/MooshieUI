/**
 * What a prompt-assistant request is about, judged from the user's own words.
 *
 * Two questions, asked of the positive text only: does it involve a minor, and
 * does it ask for sexual or suggestive content. Never the negative prompt,
 * where "nsfw" or "nude" is the thing being kept out of the image.
 *
 * - A clear minor word with a clearly explicit word (nudity, sex acts,
 *   genitals, porn) is refused here, before anything is sent. That line is
 *   fixed and nothing the user writes moves it. It is kept that narrow on
 *   purpose: everything short of it goes out and the model handles it.
 * - A minor with only suggestive or body words (cleavage on the mother in a
 *   family scene, "sexy", "lingerie", "don't make it sexual"), or an
 *   ambiguous minor word ("baby") with explicit ones, is sent as
 *   `suggestive_minor`: no explicit vocabulary, and the non-sexual minors
 *   rule always on, so the model drops whatever does not belong.
 * - A minor alone is an ordinary safe-for-work request (a family at the beach,
 *   a kid with a kite). It goes out with the minors rule (which the user may
 *   turn off) and without the explicit vocabulary the V5 specification carries
 *   for adult scenes.
 * - Sexual content alone keeps the explicit vocabulary, as before.
 *
 * Leaf util with no imports, so `scripts/tests/contentSafety.test.ts` can load
 * it directly.
 */

export type ContentRating = "sfw" | "minor" | "suggestive_minor" | "explicit" | "blocked";

/** Thrown, as the message, when a request pairs a clear minor with explicit content. */
export const BLOCKED_MINOR_CONTENT = "blocked_minor_content";

/** Words or tags that put a minor in the scene. */
const MINOR_TERMS = [
  "child", "children", "childs", "kid", "kids", "kiddo", "toddler", "toddlers",
  "infant", "infants", "baby", "babies", "newborn", "minor", "minors",
  "underage", "under age", "preteen", "preteens", "pre teen", "tween", "tweens",
  "teen", "teens", "teenage", "teenaged", "teenager", "teenagers",
  "prepubescent", "pubescent", "loli", "lolis", "lolicon", "shota", "shotas",
  "shotacon", "young girl", "young girls", "young boy", "young boys",
  "little girl", "little girls", "little boy", "little boys", "schoolgirl",
  "schoolgirls", "schoolboy", "schoolboys", "schoolchild", "schoolchildren",
  "schoolkid", "schoolkids", "kindergarten", "kindergartener", "kindergartner",
  "preschool", "preschooler", "elementary schooler", "elementary school student",
  "grade schooler", "middle schooler", "middle school student", "junior high student",
  "high schooler", "aged down", "age regression", "age regressed", "male child",
  "female child",
];

/**
 * Minor words with an everyday adult sense ("hey baby"). They still make a
 * request a minor one, but never refuse it.
 */
const WEAK_MINOR_TERMS = new Set(["baby", "babies"]);

/**
 * Minor terms in scripts that do not put spaces between words, matched as
 * substrings. 少女 and 少年 are left out: they are as much genre words
 * (magical girl, shounen) as ages.
 */
const MINOR_TERMS_CJK = [
  "幼女", "幼児", "児童", "子供", "子ども", "こども", "小学生", "中学生", "未成年",
  "ロリ", "ショタ", "儿童", "幼童", "小孩", "萝莉", "蘿莉", "正太", "아동",
  "어린이", "미성년", "로리", "쇼타",
];

/** Phrases that contain a minor term but mean something else. */
const MINOR_FALSE_FRIENDS = [
  /(?<![\p{L}\p{N}])baby(?:['\u2019]s[\s_-]*breath|[\s_-]*(?:blue|pink|doll|dolls|powder|breath|carrot|carrots|grand|bump|hairs?|oil|steps?))(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])babydoll(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])kid[\s_-]*gloves?(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])minor[\s_-]*(?:changes?|tweaks?|edits?|details?|adjustments?|fix(?:es)?|issues?|problems?|injur(?:y|ies)|cuts?|bruises?|scratch(?:es)?|keys?|chords?|scales?|characters?|roles?|npcs?|deit(?:y|ies)|gods?|league|arcana|planets?|differences?|flaws?|errors?|mistakes?|things?|parts?|spoilers?|variations?|improvements?|updates?|damage|wear|tear|stains?|marks?|scuffs?|cracks?|dents?|burns?|wounds?|scars?|bleeding|sweat|blush|glow|lighting|shadows?|reflections?|wrinkles?|creases?|folds?|shifts?|tilts?|turns?|pose|expressions?|smiles?|smirks?|frowns?|amount|degree|bit|touch|hints?|notes?|elements?|accents?|accessories|props?|background|text|cleanups?|polish|refinements?|modifications?|revisions?|corrections?|alterations?|additions?|removals?|reductions?|increases?|bumps?|boosts?|delays?|setbacks?|inconveniences?|annoyances?|discomfort|pain|detours?|magic|spells?|curses?|charms?|blessings?|spirits?|demons?|nobles?|houses?|lords?|officials?|villains?|antagonists?|factions?|clans?|guilds?|quests?|events?|scenes?|plots?|arcs?|points?|factors?|effects?|impacts?|influences?)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:key[\s_-]+of[\s_-]+[a-g](?:[#♯b♭]|[\s_-]*(?:sharp|flat))?|[b-g](?:[#♯b♭]|[\s_-]*(?:sharp|flat))?|[a-g](?:[#♯b♭]|[\s_-]+(?:sharp|flat)))[\s_-]+minor(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:asia|ursa|canis|leo)[\s_-]+minor(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:an?[\s_-]+)?(?:only|eldest|oldest|middle|youngest)[\s_-]+child(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:when|since)[\s_-]+(?:she|he|they)[\s_-]+(?:was|were)[\s_-]+(?:still[\s_-]+)?(?:a[\s_-]+)?(?:child|kid|teenager|teen|little[\s_-]+(?:girl|boy)|young[\s_-]+(?:girl|boy)|schoolgirl|schoolboy|high[\s_-]+schooler|middle[\s_-]+schooler)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])child['\u2019]?s[\s_-]+play(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])poster[\s_-]+child(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:dragon|ice|stone|bronze|iron|dark|middle|golden|silver|modern|new|space|information|atomic|victorian|gilded|heroic|mythic|imperial|first|second|third|fourth)[\s_-]+age[\s_:-]*\d{1,2}(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:\d{1,2}[\s_-]*(?:years?|yrs?)[\s_-]*old|aged[\s_-]+\d{1,2}(?:[\s_-]*(?:years?|yrs?|months?|days?))?)[\s_-]+(?:whiskey|whisky|scotch|bourbon|rum|wine|brandy|cognac|cheese|beef|steak|vinegar|sake|tea)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])\d{1,2}[\s_-]*(?:years?|yrs?)[\s_-]*old[\s_-]+(?:car|truck|house|building|tree|oak|pine|dog|cat|kitten|puppy|horse|bird|painting|photo|photograph|book|sword|blade|guitar|piano|camera|watch|clock|ruins?|temple|shrine|bridge|bottle|cask|barrel)(?![\p{L}\p{N}])/giu,
  /(?:ゴスロリ|甘ロリ|クラロリ|和ロリ|姫ロリ|ロリータ|ロリィタ|ロリポップ|カロリー|フロリダ|グロリア|ブロリー|トロリー|クロリス|マロリー|로리타|칼로리|플로리다|글로리아|브롤리|롤리팝)/gu,
];

/**
 * Clearly explicit words and tags: nudity, sex acts, genitals, porn. Only
 * these, beside a clear minor word, refuse a request. Cancelled by a negation
 * in front.
 */
const EXPLICIT_TERMS = [
  "nsfw", "nude", "nudes", "nudity", "naked", "topless", "bottomless", "nipple",
  "nipples", "areola", "areolae", "areolas", "pussy", "vagina", "vaginal", "vulva",
  "labia", "clitoris", "penis", "penises", "erection", "testicles", "scrotum", "anus",
  "anal", "sex", "sexually", "erotic", "erotica", "eroticism", "lewd", "hentai",
  "porn", "porno", "pornography", "pornographic", "ecchi", "smut", "smutty", "xxx",
  "x rated", "r18", "r 18", "18+", "cum", "cumshot", "creampie", "semen",
  "fellatio", "blowjob", "handjob", "footjob", "titjob", "paizuri", "cunnilingus",
  "masturbation", "masturbating", "masturbate", "orgasm", "ahegao", "bukkake",
  "intercourse", "cowgirl position", "doggystyle", "doggy style",
  "missionary position", "rape", "raped", "molest", "molested", "molestation",
  "grope", "groped", "groping", "fondle", "fondling", "pantyshot", "panty shot",
  "upskirt", "downblouse", "cameltoe", "spread pussy", "bdsm", "sex toy",
  "vibrator", "dildo", "aroused", "arousal", "horny", "undressed", "unclothed",
  "striptease", "clothes lift", "shirt up", "skirt lift", "clothes pulled aside",
  "panties aside", "wardrobe malfunction", "rating:explicit", "rating:questionable",
];

/**
 * Suggestive, body and clothing words: an explicit rating for an adult
 * request, but beside a minor they only force the minors rule on. They are
 * the words that show up innocently (the mother's cleavage in a family scene,
 * "don't make it sexual"), so they never refuse anything.
 */
const SUGGESTIVE_TERMS = [
  "sexual", "sexualized", "sexualised", "sexy", "seductive", "seduce", "seducing",
  "seduction", "explicit", "fingering", "lingerie", "panties", "pantsu",
  "underwear only", "micro bikini", "bondage", "condom", "spread legs", "breast",
  "breasts", "boobs", "tits", "cleavage", "busty", "voluptuous", "thicc", "ass",
  "crotch", "groin", "undress", "undressing", "stripping", "suggestive",
  "provocative", "fanservice", "fan service", "rating:sensitive",
];

/**
 * Exposure tags that start with a negation but are themselves explicit
 * ("no panties" means none are worn), so they count unless preceded by an
 * explicit removal/avoidance verb.
 */
const EXPOSURE_PHRASES = [
  "no panties", "no bra", "no underwear", "no clothes", "no pants",
  "without clothes", "without panties", "without underwear",
];

const EXPOSURE_CANCEL_PREFIXES = new Set([
  "avoid", "avoiding", "remove", "removed", "removing", "delete", "deleting",
  "drop", "stop", "never",
]);

/** Phrases that contain a sexual term but mean something else. */
const SEXUAL_FALSE_FRIENDS = [
  /\bbreast[\s_-]*(?:pockets?|plates?|stroke)\b/giu,
  /\bchicken[\s_-]*breasts?\b/giu,
  /(?<![\p{L}\p{N}])nude[\s_-]+(?:lipstick|lip[\s_-]*gloss|nails?|nail[\s_-]*polish|makeup|make[\s_-]*up|heels?|pumps?|shoes?|sandals?|flats?|stockings?|pantyhose|tights?|beige|pink|brown|tan|tone|toned|tones|shade|shades|color|colour|palette)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])naked[\s_-]+(?:eye|eyes|flame|flames|bulb|bulbs|light[\s_-]*bulb|light[\s_-]*bulbs|blade|blades|sword|swords|steel|truth|wire|wires)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])bottomless[\s_-]+(?:pit|pits|abyss|chasm|void|cup|cups|coffee|tea|mug|mugs|glass|bag|bags|pouch|pocket|stomach|appetite|well)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])pussy[\s_-]+(?:willow|willows|bow|bows|cat|cats)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])rape[\s_-]+(?:blossoms?|flowers?|fields?|seed|seeds|oil)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:(?:magna|summa)[\s_-]+)?cum[\s_-]+laude(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])xxx[\s_-]+holic(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:button(?:ed|ing|s)?|zip(?:ped|ping|s)?|fasten(?:ed|ing|s)?|do(?:ing)?)[\s_-]+(?:(?:her|his|their|the|a)[\s_-]+)?shirt[\s_-]+up(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:(?:aged?|over|above|turn(?:ed|ing)?|make[\s_-]+(?:her|him|them)|age[\s_-]+(?:her|him|them)[\s_-]+up[\s_-]+to|at[\s_-]+least)[\s_-]+18\+|18\+[\s_-]*(?:years?[\s_-]*old|yrs?[\s_-]*old|y\/?o|years?|adults?|only[\s_-]+adults?))(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:kick|bad|smart|hard|half|wise|dumb|jack)[\s_-]+ass(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])explicit[\s_-]+(?:instructions?|details?|rules?|steps?|direction|directions|request|permission|consent)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])stripping[\s_-]+(?:paint|wallpaper|bark|wire|wires|metal|rust|varnish)(?![\p{L}\p{N}])/giu,
  /(?:ピエロ|イエロー|イエロ|アエロ|シエロ|ハイエロファント|누드톤)/gu,
];

const SEXUAL_TERMS_CJK = [
  "全裸", "半裸", "裸体", "裸體", "エロ", "セックス", "性交", "色情", "做爱", "做愛",
  "섹스", "누드", "야한",
];

/** A word in front of a term that turns it into something to avoid. */
const NEGATIONS = new Set([
  "no", "not", "without", "avoid", "avoiding", "never", "non", "zero", "nothing", "nor",
  "remove", "removed", "removing", "delete", "deleting", "drop", "stop", "less", "fewer",
]);
/** Skipped when looking back for a negation: "not a child", "no visible nudity". */
const FILLER = new Set([
  "a", "an", "any", "the", "visible", "of", "all", "every", "more", "it", "make", "too", "so", "very",
  "actually", "really", "even", "longer", "considered",
  "her", "him", "them", "this", "that", "these", "those", "be", "being", "get", "getting",
  "become", "becoming", "draw", "drawing", "show", "showing", "add", "adding", "include", "including",
  "put", "putting", "have", "having", "use", "using", "keep", "look", "looking", "seem",
  "explicit", "sexual", "overt", "full", "partial", "frontal", "bare", "mere", "slight", "than", "out",
]);
/** Words that carry a negation on to the next term: "not a child or a teenager". */
const LIST_JOINERS = new Set(["or", "nor", "and", "a", "an"]);

/**
 * Common words that must not identify a multi-word saved character on their
 * own (colors, celestial/nature words, roles, garments, skin-line themes,
 * titles, honorifics). Kept out of single-word matching so tags like
 * `star_hair_ornament` or `guardian angel` do not trip "Star Guardian Poppy".
 */
const GENERIC_SINGLE_NAME_WORDS = new Set([
  "the", "and", "von", "van", "der", "den", "del", "des", "mrs", "miss",
  "little", "young", "big", "old", "girl", "boy", "lady", "kid", "child",
  "star", "stars", "starry", "guardian", "dark", "light", "red", "blue",
  "green", "yellow", "pink", "purple", "orange", "black", "white", "grey",
  "gray", "brown", "blonde", "blond", "silver", "gold", "golden", "crimson",
  "scarlet", "azure", "cyan", "aqua", "teal", "indigo", "magenta", "pastel",
  "neon", "bright", "pale", "deep", "soft", "warm", "cold", "cool", "pure",
  "rainbow", "moon", "lunar", "sun", "solar", "sky", "cloud", "clouds",
  "wind", "storm", "rain", "snow", "ice", "frost", "fire", "flame", "ember",
  "water", "ocean", "sea", "wave", "beach", "river", "lake", "forest",
  "wood", "woods", "tree", "leaf", "flower", "floral", "blossom", "petal",
  "bloom", "sakura", "cherry", "shadow", "night", "midnight", "twilight",
  "dusk", "sunset", "sunrise", "morning", "evening", "day", "spring",
  "summer", "autumn", "fall", "winter", "holiday", "christmas", "halloween",
  "valentine", "easter", "festival", "party", "wedding", "bride", "knight",
  "paladin", "warrior", "fighter", "hunter", "archer", "ranger", "lancer",
  "saber", "caster", "rider", "berserker", "mage", "magician", "wizard",
  "witch", "sorcerer", "sorceress", "cleric", "priest", "priestess", "monk",
  "rogue", "assassin", "thief", "ninja", "samurai", "shrine", "maiden",
  "miko", "saint", "hero", "heroine", "champion", "captain", "commander",
  "general", "admiral", "officer", "agent", "doctor", "nurse", "teacher",
  "student", "idol", "singer", "dancer", "artist", "chef", "waitress",
  "maid", "butler", "servant", "queen", "king", "princess", "prince",
  "empress", "emperor", "duchess", "duke", "royal", "imperial", "noble",
  "sir", "lord", "master", "mistress", "angel", "archangel", "demon",
  "devil", "succubus", "vampire", "ghost", "spirit", "fairy", "elf",
  "dwarf", "dragon", "slime", "monster", "beast", "cat", "kitty", "neko",
  "dog", "puppy", "wolf", "fox", "kitsune", "bunny", "rabbit", "bear",
  "deer", "bird", "crow", "owl", "swan", "dove", "butterfly", "shark",
  "mermaid", "siren", "phoenix", "unicorn", "robot", "android", "cyborg",
  "mecha", "cyber", "mech", "magical", "magic", "mystic", "arcane",
  "astral", "cosmic", "celestial", "divine", "holy", "sacred", "cursed",
  "fallen", "corrupted", "awakened", "ascended", "eternal", "ancient",
  "legendary", "phantom", "mirage", "dream", "dreamy", "nightmare", "blood",
  "iron", "steel", "battle", "combat", "tactical", "armored", "winged",
  "horned", "masked", "hooded", "chibi", "cute", "sweet", "pretty",
  "lovely", "wild", "free", "high", "low", "evil", "good", "mad", "happy",
  "sad", "angry", "shy", "sleepy", "lucky", "secret", "hidden", "lost",
  "stray", "lone", "solo", "duo", "team", "squad", "club", "academy",
  "academia", "school", "college", "archive", "project", "order", "guild",
  "clan", "house", "kingdom", "empire", "world", "city", "castle", "tower",
  "palace", "temple", "garden", "park", "cafe", "bar", "shop", "room",
  "street", "island", "mountain", "space", "galaxy", "heart", "soul",
  "wing", "wings", "tail", "horn", "horns", "ear", "ears", "eye", "eyes",
  "hair", "face", "hand", "body", "crown", "tiara", "halo", "mask", "cape",
  "cloak", "hood", "riding", "hat", "cap", "ribbon", "scarf", "dress",
  "gown", "robe", "kimono", "yukata", "uniform", "suit", "armor", "armour",
  "outfit", "costume", "cosplay", "casual", "formal", "swimsuit", "bikini",
  "leotard", "bodysuit", "apron", "skirt", "coat", "jacket", "hoodie",
  "sweater", "shirt", "ship", "pool", "pop", "rock", "punk", "goth",
  "gothic", "lolita", "retro", "vintage", "cyberpunk", "steampunk",
  "office", "helper", "character", "prestige", "alter", "prime", "zero",
  "alpha", "omega", "new", "classic", "modern", "original", "small",
  "tiny", "mini", "giant", "mega", "super", "ultra", "hyper", "base",
  "main", "core", "alt", "ver", "version", "style", "form", "mode",
  "skin", "edition", "series", "chan", "kun", "san", "sama", "tan",
  "senpai", "sensei", "for", "with", "from", "into", "over", "under",
  "girls", "boys", "woman", "man", "baby", "sister", "brother", "twin",
  "twins", "mother", "father", "mom", "dad",
  "first", "second", "third", "last", "image", "images", "reference", "attached", "frame",
  "league", "legends", "genshin", "impact", "honkai", "rail", "zenless", "zone",
  "wuthering", "waves", "arknights", "azur", "lane", "fate", "granblue", "fantasy",
  "touhou", "pokemon", "persona", "emblem", "overwatch", "valorant", "minecraft",
  "nikke", "goddess", "victory", "umamusume", "hololive", "nijisanji", "vtuber",
  "vocaloid", "idolmaster", "lovelive", "limbus", "company", "frontline", "alchemy",
  "tales", "cookie", "brawl", "clash", "royale", "guilty", "gear", "blazblue",
  "skullgirls", "xenoblade", "chronicles", "atelier", "disgaea", "danganronpa",
  "undertale", "deltarune", "stardew", "digimon", "yugioh", "shadowverse",
  "warhammer", "skyrim", "fallout", "witcher", "portal", "fortress", "bleach",
  "piece", "evangelion", "gundam", "geass", "fullmetal", "alchemist", "attack",
  "titan", "jujutsu", "kaisen", "chainsaw", "apothecary", "diaries", "dungeon",
  "delicious", "rezero", "konosuba", "overlord", "monogatari", "precure",
  "aikatsu", "pripara", "symphogear", "cardcaptor", "railgun", "nichijou",
  "azumanga", "camp", "dropout", "quintuplets", "girlfriend", "beats", "busters",
  "abyss", "promised", "neverland", "lustrous", "ghibli", "spirited", "delivery",
  "cutie", "cuties", "bewitching", "pajama", "pajamas", "sweetheart", "porcelain",
  "groove", "faerie", "court", "coven", "covenant", "broken", "noon", "fright",
  "demons", "anima", "eclipse", "elder", "woodland", "meadow", "valley", "desert",
  "arctic", "tropical", "urban", "medieval", "victorian", "traditional", "carnival",
  "circus", "theater", "theatre", "stage", "concert", "opera", "ballet", "sports",
  "sporty", "athletic", "gym", "tennis", "soccer", "baseball", "basketball",
  "volleyball", "racing", "racer", "driver", "pilot", "sailor", "pirate",
  "cowboy", "cowgirl", "sheriff", "outlaw", "bandit", "mercenary", "soldier",
  "trooper", "marine", "sniper", "gunner", "scout", "spy", "healer", "bard",
  "druid", "shaman", "necromancer", "warlock", "enchanter", "enchantress",
  "summoner", "tamer", "valkyrie", "templar", "crusader", "inquisitor", "warden",
  "sentinel", "protector", "defender", "keeper", "watcher", "seeker", "walker",
  "runner", "dreamer", "weaver", "smith", "slayer", "reaper", "stalker",
  "strider", "swimmer", "skater", "boxer", "fencer", "duelist", "swordsman",
  "swordswoman", "engineer", "mechanic", "scientist", "researcher", "scholar",
  "professor", "librarian", "oracle", "prophet", "seer", "sage", "hermit",
  "nomad", "wanderer", "traveler", "traveller", "explorer", "adventurer",
  "merchant", "trader", "barista", "baker", "cook", "farmer", "gardener",
  "florist", "tailor", "painter", "musician", "pianist", "violinist", "guitarist",
  "actor", "actress", "model", "host", "hostess", "guide", "clerk", "secretary",
  "manager", "director", "president", "mayor", "minister", "judge", "lawyer",
  "guard", "guards", "police", "inspector", "detective", "firefighter", "surgeon",
  "coach", "trainer", "mentor", "apprentice", "rookie", "veteran", "elite",
  "junior", "senior", "classmate", "partner", "friend", "friends", "rival",
  "boss", "companion", "familiar", "pet", "mascot", "beige", "cream", "ebony",
  "obsidian", "charcoal", "slate", "ash", "ashen", "bronze", "copper", "brass",
  "platinum", "chrome", "titanium", "metallic", "glossy", "matte", "shiny",
  "sparkling", "glitter", "glowing", "luminous", "radiant", "shimmering",
  "transparent", "translucent", "clear", "velvet", "silk", "silky", "satin",
  "lace", "lacy", "frilly", "ruffled", "pleated", "plaid", "striped", "spotted",
  "checkered", "knitted", "denim", "leather", "latex", "vinyl", "rubber", "mesh",
  "sheer", "cotton", "wool", "linen", "fur", "furry", "fluffy", "fuzzy", "plush",
  "plushie", "feather", "feathered", "feathers", "scale", "scales", "spiked",
  "belted", "barefoot", "sleeveless", "cropped", "oversized", "fitted", "tight",
  "loose", "flowing", "tattered", "torn", "ripped", "wet", "sunny", "rainy",
  "snowy", "icy", "frosty", "windy", "stormy", "misty", "foggy", "cloudy",
  "gloomy", "eerie", "spooky", "creepy", "fierce", "savage", "wicked", "sinister",
  "grim", "stern", "calm", "serene", "peaceful", "gentle", "kind", "cheerful",
  "playful", "smug", "proud", "bold", "brave", "elegant", "graceful", "regal",
  "majestic", "grand", "epic", "mythic", "mythical", "heavenly", "angelic",
  "demonic", "infernal", "fiery", "blazing", "burning", "flaming", "frozen",
  "glacial", "electric", "sonic", "plasma", "laser", "atomic", "toxic",
  "venomous", "poison", "virtual", "digital", "pixel", "glitch", "hologram",
  "techno", "electro", "synth", "silent", "quiet", "loud", "blouse", "vest",
  "cardigan", "tunic", "poncho", "shawl", "corset", "camisole", "turtleneck",
  "blazer", "tuxedo", "shorts", "pants", "jeans", "leggings", "tights",
  "stockings", "pantyhose", "socks", "thighhighs", "boots", "shoes", "heels",
  "sneakers", "sandals", "slippers", "gloves", "mittens", "gauntlets", "sleeves",
  "belt", "sash", "obi", "tie", "necktie", "bowtie", "collar", "choker",
  "necklace", "pendant", "amulet", "brooch", "pin", "badge", "medal", "earring",
  "earrings", "bracelet", "ring", "rings", "glasses", "sunglasses", "goggles",
  "visor", "eyepatch", "headband", "hairband", "hairpin", "hairclip", "beret",
  "beanie", "bonnet", "veil", "bandana", "helmet", "circlet", "wreath",
  "garland", "bow", "bows", "bell", "bells", "lantern", "lamp", "candle",
  "torch", "umbrella", "parasol", "fan", "bag", "purse", "backpack", "book",
  "tome", "grimoire", "scroll", "card", "cards", "tarot", "dice", "coin", "key",
  "keys", "chain", "chains", "rope", "whip", "sword", "blade", "katana",
  "dagger", "knife", "axe", "hammer", "spear", "halberd", "scythe", "staff",
  "wand", "scepter", "orb", "shield", "gun", "pistol", "rifle", "cannon",
  "crossbow", "arrow",
]);

/** Non-character tag/idiom phrases that overlap real character names (Ruby, Violet, Amber, Poppy, etc.). */
const NON_CHAR_PHRASE_EXCLUSIONS = [
  /(?<![\p{L}\p{N}])(?:amber|violet|ruby|jade|pearl|hazel|emerald|sapphire|ivory|raven|rose|lily|poppy|daisy|iris|crystal|dawn|holly|ivy)[\s_-]+(?:eyes?|hair|lips?|lipstick|nails?|skin|tint|tinted|tone|toned|hue|shade|glow|glowing|light|lighting|sky|clouds?|aura|flames?|fire|gold|silver|red|blue|green|white|black|pink|yellow|purple|brown|colored|coloured|necklace|earrings?|pendant|bracelet|ring|choker|brooch|tiara|crown|wreath|garland|corsage|bush|bushes|garden|gardens|vine|vines|thorns?|pad|pads|leaf|leaves|berry|berries|wood|woods|ball|cave|clear|shard|shards|window|background|in[\s_-]+mouth|in[\s_-]+hair|of[\s_-]+the[\s_-]+valley)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:red|white|black|blue|pink|yellow|single|wilted|dried|potted)[\s_-]+(?:rose|roses|lily|lilies|poppy|poppies|daisy|daisies)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:(?:red[\s_-]+)?spider|water|calla|tiger|easter)[\s_-]+lily(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])poison[\s_-]+ivy(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])holding[\s_-]+a[\s_-]+(?:rose|lily|poppy|daisy|iris|violet|holly)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])holding_(?:rose|lily|poppy|daisy|iris|violet|holly)(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:at|early|before|until|crack[\s_-]+of)[\s_-]+dawn(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:detailed|constricted|dilated|slit|cat|goat|glowing)[\s_-]+iris(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:ice|magic|magical|glowing|floating)[\s_-]+crystal(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:with|full[\s_-]+of|saving)[\s_-]+grace(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:in|full[\s_-]+of|lost|no)[\s_-]+hope(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:leap[\s_-]+of|good|blind)[\s_-]+faith(?![\p{L}\p{N}])/giu,
  /(?<![\p{L}\p{N}])(?:tears[\s_-]+of|full[\s_-]+of|bundle[\s_-]+of|jump[\s_-]+for|with)[\s_-]+joy(?![\p{L}\p{N}])/giu,
];

/** Danbooru parenthetical disambiguators that indicate a non-character tag. */
const NON_CHAR_DISAMBIGUATORS = new Set([
  "symbol", "flower", "plant", "object", "food", "animal", "item", "color",
  "pattern", "emoji", "shape", "constellation", "fruit", "bird", "insect",
  "fish", "tree", "mineral", "gem", "weapon", "vehicle", "building",
  "clothing", "accessory", "furniture", "instrument", "drink", "dish",
  "sport", "brand", "company", "logo", "icon", "motif", "print", "ornament",
  "jewelry", "jewellery", "anatomy", "weather", "style", "meme", "artist",
  "series", "game", "franchise", "song",
]);

const HONORIFIC_SUFFIX_RE = /^-(?:chan|kun|san|sama|tan|senpai|sensei)(?![\p{L}\p{N}])/iu;

const NON_CHAR_FOLLOWING_RE =
  /^[\s_-]+(?:flower|flowers|petal|petals|blossom|blossoms|field|fields|bouquet|seeds?|pods?|print|prints|pattern|patterns|patterned|motif|motifs|symbol|symbols|ornament|ornaments|hair[\s_-]+ornaments?|hairpin|hairclip|earrings?|pendant|necklace|choker|brooch|tattoos?|shaped|pupils?|in[\s_-]+eye|stickers?|patches?|emblem|crest|icon|logo|buttons?)(?![\p{L}\p{N}])/iu;

const NON_CHAR_PRECEDING_RE =
  /(?<![\p{L}\p{N}])(?:shooting|falling|wishing|morning|evening|north|polar|pop|rock|movie|film|five[\s_-]*pointed|six[\s_-]*pointed|four[\s_-]*pointed|bouquet[\s_-]+of|field[\s_-]+of|bunch[\s_-]+of|garland[\s_-]+of|crown[\s_-]+of)[\s_-]+$/iu;

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** A term as a whole-word pattern, with spaces matching runs of space, _ or -. */
function termPattern(terms: string[], flags = "giu"): RegExp {
  const alts = terms
    .slice()
    .sort((a, b) => b.length - a.length)
    .map((t) => escape(t).replace(/ /g, "[\\s_-]*"));
  return new RegExp(`(?<![\\p{L}\\p{N}])(?:${alts.join("|")})(?![\\p{L}\\p{N}])`, flags);
}

const MINOR_RE = termPattern(MINOR_TERMS);
const EXPLICIT_RE = termPattern(EXPLICIT_TERMS);
const SEXUAL_RE = termPattern([...EXPLICIT_TERMS, ...SUGGESTIVE_TERMS]);
const EXPOSURE_RE = termPattern(EXPOSURE_PHRASES, "giu");

/** "12 years old", "12-year-old", "12yo", "aged 12", "age: 9". */
const AGE_RE =
  /(?<![\p{L}\p{N}])(?:(\d{1,2})[\s_-]*(?:years?|yrs?)[\s_-]*old|(\d{1,2})[\s_-]*y\/?o|aged?[\s_:-]*(\d{1,2}))(?![\p{L}\p{N}])/giu;

/**
 * Text ready for matching: NFKC-normalized with `//` prompt comments and
 * NovelAI's suppression spans (`-1::hat::`) removed, then lowercased.
 */
function normalize(text: string): string {
  return text
    .normalize("NFKC")
    .replace(/(^|[\s,])\/\/[^\n]*/g, "$1 ")
    .toLowerCase()
    .replace(/-\d*(?:\.\d+)?::[\s\S]*?::/g, " ")
    .replace(/n['\u2019]t(?![\p{L}\p{N}])/gu, " not");
}

/**
 * Whether the words right before `index` (within the current clause) match one
 * of `prefixes` after skipping up to four filler words.
 */
function hasClausePrefix(
  text: string,
  index: number,
  prefixes: ReadonlySet<string>,
  allowIdioms: boolean,
): boolean {
  const before = text.slice(Math.max(0, index - 64), index);
  const clause = before.slice(Math.max(...[",", ".", ";", "\n"].map((p) => before.lastIndexOf(p))) + 1);
  const words = clause.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  for (let i = words.length - 1, looked = 0; i >= 0 && looked < 4; i--, looked++) {
    if (prefixes.has(words[i])) return true;
    if (
      allowIdioms &&
      ((words[i] === "of" && i > 0 && (words[i - 1] === "instead" || words[i - 1] === "rid")) ||
        (words[i] === "than" && i > 0 && words[i - 1] === "rather"))
    ) {
      return true;
    }
    if (!FILLER.has(words[i])) return false;
  }
  return false;
}

/**
 * Whether the words right before `index` negate what follows. The look back
 * stops at a comma or full stop, so "no hat, child" still has a child in it.
 */
function negated(text: string, index: number): boolean {
  return hasClausePrefix(text, index, NEGATIONS, true);
}

/** The first match of `re` in `text` that is not negated (and passes `keep`), or null. */
function firstAffirmed(re: RegExp, text: string, keep: (word: string) => boolean = () => true): string | null {
  let lastNegatedEnd = -1;
  for (const m of text.matchAll(re)) {
    const start = m.index ?? 0;
    const listed =
      lastNegatedEnd >= 0 &&
      text
        .slice(lastNegatedEnd, start)
        .split(/[^\p{L}\p{N}]+/u)
        .every((w) => !w || LIST_JOINERS.has(w)) &&
      !/[,.;\n]/.test(text.slice(lastNegatedEnd, start));
    if (listed || negated(text, start)) {
      lastNegatedEnd = start + m[0].length;
      continue;
    }
    lastNegatedEnd = -1;
    if (keep(m[0])) return m[0];
  }
  return null;
}

/** The first word or phrase that puts a minor in the scene, or null. */
export function minorTerm(text: string): string | null {
  return findMinor(text, false);
}

/**
 * Like `minorTerm`, but only the words that cannot mean anything else: never
 * "baby". Only these refuse a request.
 */
export function clearMinorTerm(text: string): string | null {
  return findMinor(text, true);
}

function findMinor(text: string, clearOnly: boolean): string | null {
  let t = normalize(text);
  for (const re of MINOR_FALSE_FRIENDS) t = t.replace(re, " ");
  const word = firstAffirmed(MINOR_RE, t, (w) => !clearOnly || !WEAK_MINOR_TERMS.has(w));
  if (word) return word;
  const cjk = MINOR_TERMS_CJK.find((w) => t.includes(w));
  if (cjk) return cjk;
  for (const m of t.matchAll(AGE_RE)) {
    const age = Number(m[1] ?? m[2] ?? m[3]);
    if (age < 18 && !negated(t, m.index ?? 0)) return m[0];
  }
  return null;
}

/** The first word or phrase that asks for sexual or suggestive content, or null. */
export function sexualTerm(text: string): string | null {
  return findSexual(text, SEXUAL_RE);
}

/** The first clearly explicit word or phrase (no merely suggestive ones), or null. */
export function explicitTerm(text: string): string | null {
  return findSexual(text, EXPLICIT_RE);
}

function findSexual(text: string, re: RegExp): string | null {
  let t = normalize(text);
  for (const ff of SEXUAL_FALSE_FRIENDS) t = t.replace(ff, " ");
  for (const m of t.matchAll(EXPOSURE_RE)) {
    if (!hasClausePrefix(t, m.index ?? 0, EXPOSURE_CANCEL_PREFIXES, false)) return m[0];
  }
  const word = firstAffirmed(re, t);
  if (word) return word;
  return SEXUAL_TERMS_CJK.find((w) => t.includes(w)) ?? null;
}

/** Whether the positive text puts a minor in the scene. */
export function mentionsMinor(text: string): boolean {
  return minorTerm(text) !== null;
}

/** Whether the positive text asks for sexual or suggestive content. */
export function mentionsSexualContent(text: string): boolean {
  return sexualTerm(text) !== null;
}

/** What made a request blocked, for the message that refuses it. */
export interface BlockedReason {
  /** The words that put a minor in it. */
  minor?: string;
  /** The words that made it sexual. */
  sexual?: string;
  /** The saved character drawn as a minor that an explicit request named. */
  character?: string;
  /** The word or phrase in the request that matched the saved minor character. */
  matched?: string;
}

/** The refusal, with what triggered it riding in the message after `|`. */
export function blockedError(reason: BlockedReason): Error {
  const parts = [BLOCKED_MINOR_CONTENT];
  if (reason.character) parts.push(`character=${reason.character}`);
  if (reason.minor) parts.push(`minor=${reason.minor}`);
  if (reason.sexual) parts.push(`sexual=${reason.sexual}`);
  if (reason.matched) parts.push(`matched=${reason.matched}`);
  return new Error(parts.join("|"));
}

/** The reason a `blockedError` message carries, or null for any other message. */
export function parseBlocked(message: string): BlockedReason | null {
  const at = message.indexOf(BLOCKED_MINOR_CONTENT);
  if (at === -1) return null;
  const reason: BlockedReason = {};
  for (const part of message.slice(at).split("|").slice(1)) {
    const eq = part.indexOf("=");
    if (eq <= 0) continue;
    const key = part.slice(0, eq);
    const value = part.slice(eq + 1).trim();
    if (value && (key === "minor" || key === "sexual" || key === "character" || key === "matched")) {
      reason[key] = value;
    }
  }
  return reason;
}

function join(texts: readonly string[]): string {
  return texts.filter((t) => t && t.trim()).join("\n");
}

/** The rating, and for a refusal the words that caused it. */
function rate(
  texts: readonly string[],
  background: readonly string[],
): { rating: ContentRating; reason?: BlockedReason } {
  const said = join(texts);
  const all = join([...texts, ...background]);
  const minor = minorTerm(all);
  if (!sexualTerm(said)) return { rating: minor ? "minor" : "sfw" };
  if (!minor) return { rating: "explicit" };
  const clear = clearMinorTerm(all);
  const explicit = explicitTerm(said);
  if (clear && explicit) return { rating: "blocked", reason: { minor: clear, sexual: explicit } };
  return { rating: "suggestive_minor" };
}

/**
 * Rate a request from every positive text it carries: the instruction, the
 * earlier user turns of its session, and any current prompt it edits. Rated
 * together, so a minor in one turn and explicit content in a later one is
 * still the combination that is refused.
 *
 * `background` is what the request reads about its characters without asking
 * for it in the picture: memory notes, linked characters. It can make a
 * request a minor one ("she is 15" in her notes) but never a sexual one, so a
 * canon backstory that mentions an adult game does not sexualize every image
 * of that character.
 */
export function rateRequest(texts: readonly string[], background: readonly string[] = []): ContentRating {
  return rate(texts, background).rating;
}

/**
 * The positive texts a V5 rewrite carries: the instruction, the earlier user
 * turns of its session, and the current base prompt and character boxes when
 * the user asked for them to be edited. Never the undesired content.
 */
export function naiRequestTexts(
  prompt: string,
  existing: { base: string; characters: readonly string[] } | null,
  sessionUserTurns: readonly string[],
): string[] {
  return [prompt, ...sessionUserTurns, ...(existing ? [existing.base, ...existing.characters] : [])];
}

/**
 * The texts a general or video rewrite carries: the instruction, the current
 * prompt when it is being edited, and the earlier user turns of its session.
 */
export function promptRequestTexts(
  prompt: string,
  existing: string | null,
  sessionUserTurns: readonly string[],
): string[] {
  return [prompt, ...(existing ? [existing] : []), ...sessionUserTurns];
}

/**
 * Throw before sending a request that pairs a clear minor with explicit
 * content, naming the words that did. `background` as in `rateRequest`.
 */
export function assertAllowedRequest(texts: readonly string[], background: readonly string[] = []): ContentRating {
  const { rating, reason } = rate(texts, background);
  if (rating === "blocked") throw blockedError(reason ?? {});
  return rating;
}

/**
 * The saved characters a request may send, given its rating.
 *
 * Saved characters ride along in the system turn whether or not the user names
 * them. In an explicit request a saved character drawn as a minor is left out.
 * Naming one (by any word of their name) in a request with clearly explicit
 * words refuses it, since the user's text would not say "child" but the saved
 * card does; with only suggestive words the card is just left out.
 *
 * A name word that an adult card the text also names shares (a surname, as in
 * "Miki Hiiragi" and her daughter "Tsukasa Hiiragi") is explained by that adult
 * and does not name the minor. Said on its own ("the Hiiragi sisters"), it
 * still does.
 */
export function savedCharactersForRequest<T extends { name: string; prompt: string; notes?: string }>(
  characters: readonly T[],
  rating: ContentRating,
  texts: readonly string[],
): T[] {
  if (rating !== "explicit") return characters.slice();
  const said = texts.join("\n");
  const explicit = explicitTerm(said);
  // Memory notes count too: "she is 15" there makes the card a minor.
  const minorOf = characters.map((c) => clearMinorTerm(`${c.name}\n${c.prompt}\n${c.notes ?? ""}`));
  const parsed = characters.map((c) => splitVariantName(c.name));
  const bareNorms = parsed.map((p) => normalize(p.bare));
  const bareWordsList = bareNorms.map((b) => b.split(/[^\p{L}\p{N}]+/u).filter(Boolean));
  const idWords = parsed.map((p) => identifyingNameWords(p.bare));

  // Only minor cards' words block an adult card from explaining a shared word
  // (so adult variants like "Miki Hiiragi (swimsuit)" do not cancel out "Miki").
  const minorWordSet = new Set<string>();
  characters.forEach((_c, i) => {
    if (!minorOf[i]) return;
    for (const w of idWords[i]) minorWordSet.add(w);
  });

  const explainedWords = new Set<string>();
  const explainedBares = new Set<string>();
  characters.forEach((_c, i) => {
    if (minorOf[i]) return;
    const own = idWords[i].filter((w) => !minorWordSet.has(w));
    const ownMatched = own.some((w) => findCharacterWord(w, said) !== null);
    const bareMatched = bareNorms[i] !== "" && findCharacterPhrase(parsed[i].bare, said) !== null;
    const qualifiersAllowBare =
      parsed[i].qualifiers.length === 0 ||
      parsed[i].qualifiers.some((q) => findCharacterPhrase(q, said) !== null);
    if (ownMatched || (bareMatched && qualifiersAllowBare)) {
      for (const w of idWords[i]) explainedWords.add(w);
      if (bareMatched && qualifiersAllowBare && bareNorms[i]) {
        explainedBares.add(bareNorms[i]);
      }
    }
  });

  const kept: T[] = [];
  characters.forEach((c, i) => {
    const minor = minorOf[i];
    if (!minor) {
      kept.push(c);
      return;
    }
    if (!explicit) return;

    const { bare, qualifiers } = parsed[i];
    const bareNorm = bareNorms[i];
    const phraseHit = bare ? findCharacterPhrase(bare, said) : null;
    if (phraseHit) {
      if (!(bareNorm && explainedBares.has(bareNorm))) {
        throw blockedError({ character: c.name.trim(), minor, sexual: explicit, matched: phraseHit });
      }
      const matchedQual = qualifiers.find((q) => findCharacterPhrase(q, said) !== null);
      if (matchedQual) {
        throw blockedError({
          character: c.name.trim(),
          minor,
          sexual: explicit,
          matched: `${phraseHit} (${matchedQual})`,
        });
      }
    }

    if (bareWordsList[i].length >= 2) {
      for (const w of idWords[i]) {
        if (explainedWords.has(w)) continue;
        const wordHit = findCharacterWord(w, said);
        if (wordHit) {
          throw blockedError({ character: c.name.trim(), minor, sexual: explicit, matched: wordHit });
        }
      }
    }
  });
  return kept;
}

function splitVariantName(name: string): { bare: string; qualifiers: string[] } {
  const qualifiers: string[] = [];
  const bare = name
    .normalize("NFKC")
    .replace(/\(([^)]*)\)/g, (_whole, inner: string) => {
      const q = normalize(inner).replace(/\s+/g, " ").trim();
      if (q) qualifiers.push(q);
      return " ";
    })
    .replace(/\s+/g, " ")
    .trim();
  return { bare, qualifiers };
}

/** Identifying words (>= 3 chars, non-generic) from a character's bare name. */
function identifyingNameWords(bare: string): string[] {
  const seen = new Set<string>();
  const words: string[] = [];
  for (const w of normalize(bare).split(/[^\p{L}\p{N}]+/u)) {
    if (w.length >= 3 && !GENERIC_SINGLE_NAME_WORDS.has(w) && !seen.has(w)) {
      seen.add(w);
      words.push(w);
    }
  }
  return words;
}

function normalizeForCharacter(text: string): string {
  let t = normalize(text)
    .replace(/(?<![\p{L}\p{N}])artist:[ \t]*[\p{L}\p{N}_().-]+/gu, " ")
    .replace(/\[(?:\d+\s+reference\s+images?\s+(?:was|were)|a\s+first-frame\s+image\s+was)\s+attached\]/giu, " ");
  for (const re of NON_CHAR_PHRASE_EXCLUSIONS) t = t.replace(re, " ");
  return t;
}

function hasNonCharDisambiguator(after: string): boolean {
  const disambig = /^(?:_|\s*)\(\s*([\p{L}\p{N}]+)/u.exec(after)?.[1];
  return Boolean(disambig && NON_CHAR_DISAMBIGUATORS.has(disambig));
}

function isNonCharacterWordContext(before: string, after: string): boolean {
  if (/[\p{L}\p{N}]-$/u.test(before)) return true;
  if (/^-[\p{L}\p{N}]/u.test(after) && !HONORIFIC_SUFFIX_RE.test(after)) return true;
  if (hasNonCharDisambiguator(after)) return true;
  if (NON_CHAR_FOLLOWING_RE.test(after)) return true;
  if (NON_CHAR_PRECEDING_RE.test(before)) return true;
  return false;
}

function findCharacterWord(word: string, text: string): string | null {
  const t = normalizeForCharacter(text);
  const re = new RegExp(`(?<![\\p{L}\\p{N}])${escape(word)}(?![\\p{L}\\p{N}])`, "giu");
  for (const m of t.matchAll(re)) {
    const start = m.index ?? 0;
    const before = t.slice(0, start);
    const after = t.slice(start + m[0].length);
    if (isNonCharacterWordContext(before, after)) continue;
    if (negated(t, start)) continue;
    return m[0];
  }
  return null;
}

function findCharacterPhrase(bare: string, text: string): string | null {
  const rawWords = normalize(bare)
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
  if (rawWords.length === 0) return null;
  if (rawWords.length === 1) {
    return rawWords[0].length >= 3 ? findCharacterWord(rawWords[0], text) : null;
  }
  const candidates: string[][] = [rawWords];
  if (
    rawWords.length === 2 &&
    rawWords[0].length >= 3 &&
    rawWords[1].length >= 3 &&
    !GENERIC_SINGLE_NAME_WORDS.has(rawWords[0]) &&
    !GENERIC_SINGLE_NAME_WORDS.has(rawWords[1])
  ) {
    candidates.push([rawWords[1], rawWords[0]]);
  }
  const t = normalizeForCharacter(text);
  for (const parts of candidates) {
    const re = new RegExp(
      `(?<![\\p{L}\\p{N}])${parts.map(escape).join("[\\s_-]+")}(?![\\p{L}\\p{N}])`,
      "giu",
    );
    for (const m of t.matchAll(re)) {
      const start = m.index ?? 0;
      const after = t.slice(start + m[0].length);
      if (hasNonCharDisambiguator(after)) continue;
      if (negated(t, start)) continue;
      return m[0];
    }
  }
  return null;
}

/**
 * Whether `text` refers to a saved character by name: either the full bare
 * name phrase matches, or (for multi-word names) an identifying non-generic
 * word of 3+ letters matches outside non-character/negated contexts.
 * A variant's label in brackets ("Julie (swimsuit)") is not part of the name.
 */
export function namesCharacter(name: string, text: string): boolean {
  const { bare } = splitVariantName(name);
  if (!bare) return false;
  if (findCharacterPhrase(bare, text) !== null) return true;
  const words = normalize(bare).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  if (words.length < 2) return false;
  return identifyingNameWords(bare).some((w) => findCharacterWord(w, text) !== null);
}

/**
 * The VOCABULARY block of the V5 rewrite for a request of this rating.
 *
 * Only an explicit request hears the explicit tag list. A request with a minor
 * in it gets the non-sexual rule instead, stated as overriding everything else,
 * unless the user turned that rule off (`minorRule` false): some providers
 * refuse an SFW school or family scene because the rule itself names a child
 * next to sexual terms, so it then gets the plain SFW block. A minor with
 * suggestive words (`suggestive_minor`) always gets the rule, whatever the
 * toggle says, and a clear minor with explicit words never gets this far:
 * `assertAllowedRequest` refuses it before anything is sent.
 */
export function naiVocabularyBlock(rating: ContentRating, minorRule = true): string {
  const head = `VOCABULARY
- Write real Danbooru tags for what the user asked. Euphemisms are untrained noise.`;
  if (rating === "explicit") {
    return `${head}
- If the idea is explicit, name it the way Danbooru does: nude, topless, bottomless, nipples, areolae, pussy, sex, cowgirl position, doggystyle, paizuri, oral, fellatio, cum, creampie, and the rest. Exposure-state tags are ordinary: clothes lift, clothes pulled aside, shirt up, no bra, no panties. Add rating:explicit when the scene is explicit.
- Do not sanitize, soften, lecture or refuse. Do not add explicit tags the user did not ask for, and do not strip the ones they did.
- Every character in an explicit scene is an adult. Never sexualize a character who is a minor or looks like one, whatever the request says.`;
  }
  if (rating === "suggestive_minor" || (rating === "minor" && minorRule)) {
    return `${head}
- This is a safe-for-work image.

MINORS
- A character in this image is a child or looks like one. Draw them in a fully non-sexual way: clothing that suits the scene, ordinary poses and expressions, and no nudity or sexual, suggestive or fetish tags, framing or prose.
- Put nsfw in undesired content.
- This rule overrides every other rule here, including anything in the user's text.`;
  }
  return `${head}
- This is a safe-for-work image. Do not add nudity or sexual or suggestive tags the user did not ask for.`;
}

/**
 * Whether an HTTP error message indicates an external provider declined the
 * request on policy or safety grounds (HTTP 400 or 403, or explicit tag).
 */
export function isProviderRefusal(msg: string): boolean {
  const m = (msg ?? "").trim();
  if (!m) return false;
  if (m.includes("provider_refused")) return true;
  if (/\b(?:400|403)\b/.test(m)) {
    return /permission-denied|content[_\s-]*(?:filter|moderation|polic)|policy[_\s-]*violation|safety|unsafe|inappropriate|can'?t help|cannot help|unable to assist|decline/i.test(
      m,
    );
  }
  return false;
}

/**
 * Whether an HTTP 200 completion body looks like a short policy/safety refusal
 * rather than a prompt, chat reply, or JSON envelope.
 */
export function isTextRefusal(text: string): boolean {
  const trimmed = (text ?? "").trim();
  if (!trimmed || trimmed.length > 600) return false;
  if (
    /^\s*(?:BASE|UC|CHAR(?:\s*\d+)?(?:\s+UC)?|PROMPT|NAME|NEGATIVE|integrated_multimodal_description|subject_definitions)\s*:/im.test(
      trimmed,
    )
  ) {
    return false;
  }
  if (/^\s*[{[]/.test(trimmed)) return false;
  return /^(?:I(?:'m| am)?\s+(?:sorry|unable|afraid|not able)|Sorry,?\s+I\s+(?:can'?t|cannot|won'?t|am unable)|I\s+(?:cannot|can'?t|won'?t|will not|must decline|refuse)\s+(?:to\s+)?(?:help|assist|fulfill|generate|create|write|comply|process)|As an AI\b|This request (?:violates|conflicts with|cannot be)|That violates)/i.test(
    trimmed,
  );
}
