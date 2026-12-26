//! One name per genre. A catalogue answers in the language it was read in and
//! mixes two in one library, so a genre is stored under its French name.

/// The stored form of a comma-joined genre list, each name once.
pub(crate) fn unify(csv: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for tag in csv.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let known = NAMES
            .iter()
            .find(|(from, _)| from.eq_ignore_ascii_case(tag))
            .map_or(std::slice::from_ref(&tag), |(_, to)| to);
        for name in known {
            if !out.contains(name) {
                out.push(name);
            }
        }
    }
    out.join(",")
}

const NAMES: [(&str, &[&str]); 36] = [
    ("Action & Adventure", &["Action", "Aventure"]),
    ("Action/Adventure", &["Action", "Aventure"]),
    ("Adventure", &["Aventure"]),
    ("Biography", &["Biographie"]),
    ("Children", &["Jeunesse"]),
    ("Comedy", &["Comédie"]),
    ("Crime Drama", &["Crime", "Drame"]),
    ("Documentary", &["Documentaire"]),
    ("Drama", &["Drame"]),
    ("Family", &["Familial"]),
    ("Fantasy", &["Fantastique"]),
    ("Food", &["Cuisine"]),
    ("Game Show", &["Jeu télévisé"]),
    ("History", &["Histoire"]),
    ("Horror", &["Horreur"]),
    ("Kids", &["Jeunesse"]),
    ("Martial Arts", &["Arts martiaux"]),
    ("Mini-Series", &["Mini-série"]),
    ("Miniseries", &["Mini-série"]),
    ("Music", &["Musique"]),
    ("Mystery", &["Mystère"]),
    ("News", &["Actualités"]),
    ("Reality", &["Téléréalité"]),
    ("Reality-TV", &["Téléréalité"]),
    ("Sci-Fi", &["Science-Fiction"]),
    ("Sci-Fi & Fantasy", &["Science-Fiction", "Fantastique"]),
    ("Science Fiction", &["Science-Fiction"]),
    (
        "Science-Fiction & Fantastique",
        &["Science-Fiction", "Fantastique"],
    ),
    ("Short", &["Court-métrage"]),
    ("Soap", &["Feuilleton"]),
    ("Sports", &["Sport"]),
    ("Talk", &["Talk-show"]),
    ("Talk Show", &["Talk-show"]),
    ("Travel", &["Voyage"]),
    ("TV Movie", &["Téléfilm"]),
    ("War", &["Guerre"]),
];

#[cfg(test)]
mod tests {
    use super::unify;

    #[test]
    fn a_genre_named_in_two_languages_is_one_genre() {
        assert_eq!(
            unify("Adventure,Comédie,Aventure,Comedy,Western"),
            "Aventure,Comédie,Western"
        );
        assert_eq!(
            unify("Action,Action & Adventure,Science Fiction"),
            "Action,Aventure,Science-Fiction"
        );
        assert_eq!(unify(""), "");
    }
}
