//! The computer opponents: ten characters, from beginner to master. Their
//! strength maps to `chess_engine::strength`, and the Elo shown is the one
//! measured against Stockfish (see the README).

use crate::i18n::n_;

/// `title` and `bio` are translated where shown (`tr`).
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
        title: n_("7 ans, plein d'enthousiasme"),
        bio: n_("Il vient d'apprendre la marche du cavalier et la montre à tout le monde."),
        elo: 600,
        strength: 1,
        portrait: portrait!("leo"),
    },
    Opponent {
        name: "Mamie Josette",
        title: n_("Tricote entre deux coups"),
        bio: n_("Elle ne prend jamais une pièce sans proposer un biscuit."),
        elo: 850,
        strength: 2,
        portrait: portrait!("josette"),
    },
    Opponent {
        name: "Kévin",
        title: n_("Le stagiaire pressé"),
        bio: n_("Il joue vite, très vite. Parfois un peu trop."),
        elo: 1100,
        strength: 3,
        portrait: portrait!("kevin"),
    },
    Opponent {
        name: "Sophie",
        title: n_("Professeure de maths"),
        bio: n_("Elle compte chaque échange, puis le recompte."),
        elo: 1200,
        strength: 4,
        portrait: portrait!("sophie"),
    },
    Opponent {
        name: "Capitaine Bertrand",
        title: n_("Marin à la retraite"),
        bio: n_("À l'abordage dès le dixième coup, quoi qu'il en coûte."),
        elo: 1450,
        strength: 5,
        portrait: portrait!("bertrand"),
    },
    Opponent {
        name: "Inès",
        title: n_("Championne du club"),
        bio: n_("Trois titres d'affilée, et une passion pour les finales."),
        elo: 1650,
        strength: 6,
        portrait: portrait!("ines"),
    },
    Opponent {
        name: "Docteur Hugo",
        title: n_("Pharmacien, roi du blitz"),
        bio: n_("Sérieux le jour, redoutable la nuit sur les parties rapides."),
        elo: 1750,
        strength: 7,
        portrait: portrait!("hugo"),
    },
    Opponent {
        name: "Aïko",
        title: n_("La jeune prodige"),
        bio: n_("Douze ans et déjà la terreur des tournois de la région."),
        elo: 2100,
        strength: 8,
        portrait: portrait!("aiko"),
    },
    Opponent {
        name: "Professeur Volkov",
        title: n_("Maître international"),
        bio: n_("Il a écrit trois livres sur la défense Grünfeld. Il les connaît par cœur."),
        elo: 2150,
        strength: 9,
        portrait: portrait!("volkov"),
    },
    Opponent {
        name: "L'Oracle",
        title: n_("Le moteur à pleine puissance"),
        bio: n_("Personne ne sait d'où il vient. Il ne se trompe presque jamais."),
        elo: 2800,
        strength: 10,
        portrait: portrait!("oracle"),
    },
];
