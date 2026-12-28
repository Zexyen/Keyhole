//! YAML the way mods rely on it: numbers keep their spelling and a repeated key replaces the first.
//! The stock loader turns the entry name `0000` into 0 and rejects repeated keys.
use super::Res;
use std::collections::HashMap;
use yaml_rust2::parser::{Event, EventReceiver, Parser};
use yaml_rust2::scanner::TScalarStyle;
use yaml_rust2::{Yaml, yaml::Hash};

#[derive(Default)]
struct Loader {
    /// Open lists and maps, with their anchor and, in a map, the key waiting for its value.
    open: Vec<(Yaml, usize, Option<Yaml>)>,
    anchors: HashMap<usize, Yaml>,
    root: Option<Yaml>,
}

impl Loader {
    fn add(&mut self, node: Yaml, anchor: usize) {
        if anchor > 0 {
            self.anchors.insert(anchor, node.clone());
        }
        match self.open.last_mut() {
            Some((Yaml::Array(a), ..)) => a.push(node),
            Some((Yaml::Hash(h), _, key)) => match key.take() {
                Some(k) => {
                    h.insert(k, node);
                }
                None => *key = Some(node),
            },
            _ => {
                self.root.get_or_insert(node);
            }
        }
    }
}

impl EventReceiver for Loader {
    fn on_event(&mut self, event: Event) {
        match event {
            Event::Scalar(text, style, anchor, _) => {
                let node = match Yaml::from_str(&text) {
                    _ if style != TScalarStyle::Plain => Yaml::String(text),
                    Yaml::Integer(n) if n.to_string() != text => Yaml::Real(text),
                    node => node,
                };
                self.add(node, anchor);
            }
            Event::Alias(id) => {
                let node = self.anchors.get(&id).cloned().unwrap_or(Yaml::BadValue);
                self.add(node, 0);
            }
            Event::SequenceStart(anchor, _) => self.open.push((Yaml::Array(vec![]), anchor, None)),
            Event::MappingStart(anchor, _) => self.open.push((Yaml::Hash(Hash::new()), anchor, None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let (node, anchor, _) = self.open.pop().unwrap();
                self.add(node, anchor);
            }
            _ => (),
        }
    }
}

/// The first document in `text`.
pub fn load(text: &str) -> Res<Yaml> {
    let mut loader = Loader::default();
    Parser::new_from_str(text).load(&mut loader, false).map_err(|e| e.to_string())?;
    Ok(loader.root.unwrap_or(Yaml::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_spelling_and_the_last_duplicate() {
        let y = load("a: &x {n: 0000, f: -0, h: 0x1F, q: '12', i: 7}\nb: *x\nb2: 1\nb2: 2").unwrap();
        for m in ["a", "b"] {
            assert_eq!(y[m]["n"], Yaml::Real("0000".into()));
            assert_eq!(y[m]["f"], Yaml::Real("-0".into()));
            assert_eq!(y[m]["h"], Yaml::Real("0x1F".into()));
            assert_eq!((&y[m]["q"], &y[m]["i"]), (&Yaml::String("12".into()), &Yaml::Integer(7)));
        }
        assert_eq!(y["b2"], Yaml::Integer(2));
        assert!(load("a: [").is_err());
    }
}
