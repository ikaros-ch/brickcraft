//! The window's language: English, or Greek (work in progress: the menus, toolbar, tabs, side
//! panels, welcome screen, Settings and render window are translated; the rest is still in
//! English). `t` turns an English text into the chosen language's, or leaves it as it is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static GREEK: AtomicBool = AtomicBool::new(false);

pub fn set_greek(on: bool) {
    GREEK.store(on, Ordering::Relaxed);
}

pub fn greek() -> bool {
    GREEK.load(Ordering::Relaxed)
}

/// The language saved in the settings file ("el" for Greek).
pub fn load() {
    set_greek(crate::load_settings().get("language").and_then(|v| v.as_str()) == Some("el"));
}

/// `s` in the window's language (English when there is no translation yet).
pub fn t(s: &str) -> &str {
    if !greek() {
        return s;
    }
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| GREEK_TEXT.iter().copied().collect()).get(s).copied().unwrap_or(s)
}

const GREEK_TEXT: &[(&str, &str)] = &[
    // Menus
    ("File", "Αρχείο"), ("Edit", "Επεξεργασία"), ("Model", "Μοντέλο"), ("View", "Προβολή"), ("Tool", "Εργαλεία"), ("Help", "Βοήθεια"),
    ("Open as", "Άνοιγμα ως"), ("Palette", "Παλέτα"), ("Panels", "Πάνελ"), ("Instructions (PDF)…", "Οδηγίες (PDF)…"), ("Open Example Model", "Άνοιγμα παραδείγματος"), ("Add Set Palette…", "Προσθήκη παλέτας σετ…"), ("Import", "Εισαγωγή"), ("Export As", "Εξαγωγή ως"), ("Instruction Maker", "Δημιουργός οδηγιών"),
    ("New", "Νέο"), ("Open…", "Άνοιγμα…"), ("Open Recent", "Πρόσφατα"), ("No recent models", "Κανένα πρόσφατο μοντέλο"),
    (".io model…", "Μοντέλο .io…"), ("LDraw model (.ldr, .mpd)…", "Μοντέλο LDraw (.ldr, .mpd)…"), ("LDD model (.lxf, .lxfml)…", "Μοντέλο LDD (.lxf, .lxfml)…"),
    ("Save", "Αποθήκευση"), ("Save As…", "Αποθήκευση ως…"), ("Model into this one…", "Μοντέλο μέσα σε αυτό…"),
    ("3D model (OBJ, STL) as bricks…", "Τρισδιάστατο μοντέλο (OBJ, STL) σε τουβλάκια…"), ("Picture as mosaic…", "Εικόνα ως μωσαϊκό…"),
    ("POV-Ray scene (.pov)…", "Σκηνή POV-Ray (.pov)…"), ("Mosaic…", "Μωσαϊκό…"), ("Parts list (.csv)…", "Λίστα κομματιών (.csv)…"),
    ("BrickLink wanted list (.xml)…", "Λίστα επιθυμιών BrickLink (.xml)…"), ("3D print (.stl)…", "Για τρισδιάστατη εκτύπωση (.stl)…"),
    ("Export instructions as PDF…", "Εξαγωγή οδηγιών σε PDF…"), ("Open example model", "Άνοιγμα παραδείγματος"), ("Exit", "Έξοδος"),
    ("Undo", "Αναίρεση"), ("Redo", "Επανάληψη"), ("Cut", "Αποκοπή"), ("Copy", "Αντιγραφή"), ("Paste", "Επικόλληση"), ("Delete", "Διαγραφή"),
    ("Select All", "Επιλογή όλων"), ("Invert Selection", "Αντιστροφή επιλογής"), ("Settings…", "Ρυθμίσεις…"),
    ("Add Step", "Προσθήκη βήματος"), ("Remove Step", "Αφαίρεση βήματος"), ("Merge Step", "Συγχώνευση βήματος"), ("Flip Steps", "Αντιμετάθεση βημάτων"),
    ("Move Selection to Previous Step", "Μετακίνηση επιλογής στο προηγούμενο βήμα"), ("Move Selection to Next Step", "Μετακίνηση επιλογής στο επόμενο βήμα"),
    ("Remove Empty Steps", "Αφαίρεση κενών βημάτων"), ("Create into Submodel", "Δημιουργία υπομοντέλου"), ("Edit Submodel", "Επεξεργασία υπομοντέλου"),
    ("Edit Submodel, Assembly or Flexible Part", "Επεξεργασία υπομοντέλου, συναρμολόγησης ή εύκαμπτου κομματιού"), ("View Submodel", "Προβολή υπομοντέλου"),
    ("Release Submodel", "Διάλυση υπομοντέλου"), ("Unlink Submodel", "Αποσύνδεση υπομοντέλου"), ("Return to Upper Model", "Επιστροφή στο ανώτερο μοντέλο"),
    ("Return to Main Model", "Επιστροφή στο κύριο μοντέλο"), ("Hide", "Απόκρυψη"), ("Show All", "Εμφάνιση όλων"), ("Show Only Selected Bricks", "Μόνο τα επιλεγμένα"),
    ("Set as Origin", "Ορισμός ως αρχή"), ("Add Reference Image…", "Προσθήκη εικόνας αναφοράς…"), ("Add Reference Image from File…", "Προσθήκη εικόνας αναφοράς από αρχείο…"),
    ("Add Selected Bricks to Palette Folder", "Προσθήκη επιλεγμένων σε φάκελο της παλέτας"), ("Add Selected Bricks to Recent", "Προσθήκη επιλεγμένων στα πρόσφατα"),
    ("Add Selected Bricks to Submodel Folder", "Προσθήκη επιλεγμένων σε φάκελο υπομοντέλου"), ("Pick Colour from Selection", "Χρώμα από την επιλογή"),
    ("Replace Colour of Selection Everywhere", "Αντικατάσταση του χρώματος της επιλογής παντού"), ("Stability Test", "Έλεγχος σταθερότητας"), ("Model Info…", "Πληροφορίες μοντέλου…"),
    ("Zoom In", "Μεγέθυνση"), ("Zoom Out", "Σμίκρυνση"), ("Zoom to Fit", "Προσαρμογή στην οθόνη"), ("Zoom to Selection", "Εστίαση στην επιλογή"),
    ("Perspective", "Προοπτική"), ("Camera Orientation", "Προσανατολισμός κάμερας"), ("Hide Ground", "Απόκρυψη εδάφους"), ("Show Ground", "Εμφάνιση εδάφους"),
    ("Show All Steps", "Όλα τα βήματα"), ("Seams Between Bricks", "Ραφές ανάμεσα στα τουβλάκια"), ("Show seams between bricks", "Εμφάνιση ραφών ανάμεσα στα τουβλάκια"), ("Add Viewport", "Προσθήκη προβολής"), ("Delete Viewport", "Διαγραφή προβολής"), ("Hide All Panels", "Απόκρυψη όλων των πάνελ"),
    ("Show All Panels", "Εμφάνιση όλων των πάνελ"), ("Show / Hide Side Panel", "Εμφάνιση / απόκρυψη πλαϊνού πάνελ"), ("Expand Building Palette", "Επέκταση παλέτας"),
    ("Collapse Building Palette", "Σύμπτυξη παλέτας"), ("Expand or Collapse All Buckets", "Άνοιγμα ή κλείσιμο όλων των ομάδων"), ("Recently Used Parts", "Πρόσφατα κομμάτια"),
    ("Enter Full Screen", "Πλήρης οθόνη"), ("Exit Full Screen", "Έξοδος από πλήρη οθόνη"),
    ("Instruction Maker (new)", "Δημιουργός οδηγιών (νέος)"), ("Brick Creator (Part Designer)", "Σχεδιαστής κομματιών"), ("Quick Block Maker…", "Γρήγορο τουβλάκι…"),
    ("Combine Selection into One Part…", "Ένωση επιλογής σε ένα κομμάτι…"), ("True Mirror of Selection", "Πραγματικός καθρέφτης της επιλογής"),
    ("Back to Building", "Πίσω στο χτίσιμο"), ("Navigator", "Πλοηγός"), ("Inspector", "Επιθεωρητής"), ("Reset Layout", "Επαναφορά διάταξης"),
    ("Welcome to BrickCraft", "Καλώς ήρθατε στο BrickCraft"), ("Start Tutorial", "Έναρξη εκμάθησης"), ("Controls", "Χειρισμός"),
    ("AI Assistant Chat…", "Συνομιλία με βοηθό AI…"), ("Connect AI Assistants (MCP)…", "Σύνδεση βοηθών AI (MCP)…"), ("Check for Updates…", "Έλεγχος για ενημερώσεις…"), ("Debug Info", "Πληροφορίες αποσφαλμάτωσης"),
    ("About BrickCraft", "Σχετικά με το BrickCraft"),
    // Toolbar
    ("Select", "Επιλογή"), ("Hinge", "Άρθρωση"), ("Move", "Μετακίνηση"), ("Clone", "Κλώνος"), ("Connect", "Σύνδεση"), ("Collision", "Σύγκρουση"),
    ("Snap", "Κούμπωμα"), ("Grid", "Πλέγμα"), ("Stability", "Σταθερότητα"), ("Instruction", "Οδηγίες"), ("Mosaic", "Μωσαϊκό"), ("Measure", "Μέτρηση"),
    // Tabs and panels
    ("Build", "Χτίσιμο"), ("Instructions", "Οδηγίες"), ("Brick Creator", "Σχεδιαστής κομματιών"),
    ("INSERT", "ΕΙΣΑΓΩΓΗ"), ("REPLACE", "ΑΝΤΙΚΑΤΑΣΤΑΣΗ"), ("Shapes", "Σχήματα"), ("BL Categories", "Κατηγορίες BL"), ("Colors", "Χρώματα"),
    ("Search parts (name or number)", "Αναζήτηση κομματιών (όνομα ή αριθμός)"), ("Clear", "Καθαρισμός"),
    ("COLOR PALETTE", "ΠΑΛΕΤΑ ΧΡΩΜΑΤΩΝ"), ("Paint", "Βάψιμο"), ("Eyedropper", "Σταγονόμετρο"), ("Favorite Colors", "Αγαπημένα χρώματα"), ("Content Colors", "Χρώματα του μοντέλου"),
    ("STEP LIST", "ΒΗΜΑΤΑ"), ("COLOR VALIDATOR", "ΕΛΕΓΧΟΣ ΧΡΩΜΑΤΩΝ"), ("Collapse all", "Σύμπτυξη όλων"), ("Expand all", "Ανάπτυξη όλων"),
    ("+ New step", "+ Νέο βήμα"), ("+ Step", "+ Βήμα"), ("Play steps", "Αναπαραγωγή βημάτων"), ("Stop", "Διακοπή"), ("All steps", "Όλα τα βήματα"), ("Step", "Βήμα"),
    ("Parts list", "Λίστα κομματιών"), ("Reference images", "Εικόνες αναφοράς"), ("Main Model", "Κύριο μοντέλο"), ("By step", "Ανά βήμα"),
    // Welcome screen
    ("Start", "Έναρξη"), ("Create new model", "Νέο μοντέλο"), ("Open a file…", "Άνοιγμα αρχείου…"), ("Open the example house", "Άνοιγμα του σπιτιού-παραδείγματος"),
    ("Recent files", "Πρόσφατα αρχεία"), ("Display welcome screen on start", "Εμφάνιση της οθόνης υποδοχής στην εκκίνηση"),
    // Settings
    ("Settings", "Ρυθμίσεις"), ("General", "Γενικά"), ("Parts & Studio", "Κομμάτια & Studio"), ("Updates", "Ενημερώσεις"), ("AI assistants", "Βοηθοί AI"), ("Privacy", "Απόρρητο"),
    ("Theme", "Θέμα"), ("Dark", "Σκούρο"), ("Light", "Ανοιχτό"), ("Language", "Γλώσσα"),
    ("Show the welcome screen when BrickCraft starts", "Εμφάνιση της οθόνης υποδοχής όταν ανοίγει το BrickCraft"),
    ("Parts library", "Βιβλιοθήκη κομματιών"), ("Choose folder…", "Επιλογή φακέλου…"), ("Download the official LDraw library", "Λήψη της επίσημης βιβλιοθήκης LDraw"),
    ("Choose Studio's folder…", "Επιλογή φακέλου του Studio…"), ("Custom parts", "Δικά σας κομμάτια"), ("Choose another custom parts folder…", "Επιλογή άλλου φακέλου κομματιών…"),
    ("Check for updates when BrickCraft starts", "Έλεγχος για ενημερώσεις όταν ανοίγει το BrickCraft"),
    ("Install updates automatically (used from the next start)", "Αυτόματη εγκατάσταση ενημερώσεων (από την επόμενη εκκίνηση)"), ("Check now", "Έλεγχος τώρα"),
    ("Start the AI assistant (MCP) server when BrickCraft opens", "Εκκίνηση του διακομιστή βοηθών AI (MCP) όταν ανοίγει το BrickCraft"), ("Connect an assistant…", "Σύνδεση βοηθού…"),
    // Render window
    ("PREVIEW", "ΠΡΟΕΠΙΣΚΟΠΗΣΗ"), ("Camera", "Κάμερα"), ("Move model", "Μετακίνηση μοντέλου"), ("Pick focus", "Επιλογή εστίασης"),
    ("PHOTOREAL", "ΡΕΑΛΙΣΤΙΚΗ"), ("ANIMATION", "ΚΙΝΟΥΜΕΝΗ"), ("BACKGROUND & LIGHT", "ΦΟΝΤΟ & ΦΩΣ"), ("SURROUNDINGS", "ΠΕΡΙΒΑΛΛΟΝ"),
    ("MODELS IN THE SCENE", "ΜΟΝΤΕΛΑ ΣΤΗ ΣΚΗΝΗ"), ("DEVICE", "ΣΥΣΚΕΥΗ"), ("CAMERA SETUP", "ΡΥΘΜΙΣΗ ΚΑΜΕΡΑΣ"), ("DEPTH OF FIELD", "ΒΑΘΟΣ ΠΕΔΙΟΥ"),
    ("FORMAT", "ΜΟΡΦΗ"), ("Quick picture…", "Γρήγορη εικόνα…"), ("Image size", "Μέγεθος εικόνας"),
    ("Search commands", "Αναζήτηση εντολών"),
    ("No command found", "Δεν βρέθηκε εντολή"),
    ("Workspace", "Χώρος εργασίας"),
    ("Steps", "Βήματα"),
    ("parts", "κομμάτια"),
    ("Grid size", "Μέγεθος πλέγματος"),
    ("Camera orientation", "Προσανατολισμός κάμερας"),
    ("Tools", "Εργαλεία"),
    ("Pages", "Σελίδες"),
    ("Transform", "Μετασχηματισμός"),
    ("Assist", "Βοηθήματα"),
    ("Analyze", "Ανάλυση"),
    ("Make", "Δημιουργία"),
    ("Submodels", "Υπομοντέλα"),
    ("Visibility", "Ορατότητα"),
    ("Colour", "Χρώμα"),
    ("Zoom", "Ζουμ"),
    ("Views", "Προβολές"),
    ("Window", "Παράθυρο"),
    ("Workspaces", "Χώροι εργασίας"),
    ("Part", "Κομμάτι"),
    ("Mode", "Λειτουργία"),
    ("Clipboard", "Πρόχειρο"),
    ("History", "Ιστορικό"),
    ("Outlines", "Περιγράμματα"),
    ("Mirror and turn", "Καθρέφτης και στροφή"),
    ("Display", "Εμφάνιση"),
    ("Shape", "Σχήμα"),
    ("Connectivity", "Συνδεσιμότητα"),
    ("Export", "Εξαγωγή"),
    ("Select all", "Επιλογή όλων"),
    ("Fit", "Προσαρμογή"),
    ("AI Assist", "Βοήθεια AI"),
    ("Assistant", "Βοηθός"),
    ("Chat", "Συνομιλία"),
    ("RENDER QUALITY", "ΠΟΙΟΤΗΤΑ"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn greek_has_no_duplicate_or_empty_entries() {
        let mut seen = std::collections::HashSet::new();
        for (en, el) in super::GREEK_TEXT {
            assert!(!el.is_empty() && seen.insert(*en), "{en}");
        }
    }
}
