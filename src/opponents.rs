//! The computer opponents: ten characters, from beginner to master. Their
//! strength maps to `chess_engine::strength`, and the Elo shown is the one
//! measured against Stockfish (see the README).

pub struct Opponent {
    pub name: &'static str,
    /// A short tagline shown under the name.
    pub title: &'static str,
    pub bio: &'static str,
    /// Approximate rating shown to the player.
    pub elo: u32,
    /// Engine strength, 1 to `chess_engine::MAX_STRENGTH`.
    pub strength: u8,
    /// Portrait (SVG).
    pub portrait: &'static str,
}

macro_rules! portrait {
    ($f:literal) => {
        include_str!(concat!("../assets/avatars/", $f, ".svg"))
    };
}

pub const OPPONENTS: [Opponent; 10] = [
    Opponent {
        name: "Léo",
        title: "7 ans, plein d'enthousiasme",
        bio: "Il vient d'apprendre la marche du cavalier et la montre à tout le monde.",
        elo: 600,
        strength: 1,
        portrait: portrait!("leo"),
    },
    Opponent {
        name: "Mamie Josette",
        title: "Tricote entre deux coups",
        bio: "Elle ne prend jamais une pièce sans proposer un biscuit.",
        elo: 800,
        strength: 2,
        portrait: portrait!("josette"),
    },
    Opponent {
        name: "Kévin",
        title: "Le stagiaire pressé",
        bio: "Il joue vite, très vite. Parfois un peu trop.",
        elo: 1000,
        strength: 3,
        portrait: portrait!("kevin"),
    },
    Opponent {
        name: "Sophie",
        title: "Professeure de maths",
        bio: "Elle compte chaque échange, puis le recompte.",
        elo: 1200,
        strength: 4,
        portrait: portrait!("sophie"),
    },
    Opponent {
        name: "Capitaine Bertrand",
        title: "Marin à la retraite",
        bio: "À l'abordage dès le dixième coup, quoi qu'il en coûte.",
        elo: 1400,
        strength: 5,
        portrait: portrait!("bertrand"),
    },
    Opponent {
        name: "Inès",
        title: "Championne du club",
        bio: "Trois titres d'affilée, et une passion pour les finales.",
        elo: 1600,
        strength: 6,
        portrait: portrait!("ines"),
    },
    Opponent {
        name: "Docteur Hugo",
        title: "Pharmacien, roi du blitz",
        bio: "Sérieux le jour, redoutable la nuit sur les parties rapides.",
        elo: 1800,
        strength: 7,
        portrait: portrait!("hugo"),
    },
    Opponent {
        name: "Aïko",
        title: "La jeune prodige",
        bio: "Douze ans et déjà la terreur des tournois de la région.",
        elo: 2000,
        strength: 8,
        portrait: portrait!("aiko"),
    },
    Opponent {
        name: "Professeur Volkov",
        title: "Maître international",
        bio: "Il a écrit trois livres sur la défense Grünfeld. Il les connaît par cœur.",
        elo: 2200,
        strength: 9,
        portrait: portrait!("volkov"),
    },
    Opponent {
        name: "L'Oracle",
        title: "Le moteur à pleine puissance",
        bio: "Personne ne sait d'où il vient. Il ne se trompe presque jamais.",
        elo: 2400,
        strength: 10,
        portrait: portrait!("oracle"),
    },
];
