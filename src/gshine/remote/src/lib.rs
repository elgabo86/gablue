//! Bibliothèque commune au serveur `gremote-streamd` et au client natif
//! `gremote-client` : pont KWin (screencast + fake_input), redimensionnement
//! de sortie virtuelle, presse-papiers et mappage clavier.

pub mod clipboard;
pub mod cursor;
pub mod keymap;
pub mod kwin;
pub mod output;
pub mod transfer;
