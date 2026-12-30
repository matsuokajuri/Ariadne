use super::*;
use crate::resolve::NoResolver;

/// Hands out a picture for every name asked for.
struct Shelf;

impl Resolver for Shelf {
    fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
        match name {
            "look/wall.jpg" => Ok(vec![0xFF, 0xD8, 0xFF]),
            _ => Err("missing".into()),
        }
    }
}

fn square(id: &str, corners: &str) -> String {
    format!(
        "<gml:Polygon gml:id=\"{id}\"><gml:exterior><gml:LinearRing gml:id=\"{id}r\">\
         <gml:posList>{corners}</gml:posList></gml:LinearRing></gml:exterior></gml:Polygon>"
    )
}

fn city(system: &str, inside: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?><core:CityModel xmlns:core=\"http://www.opengis.net/citygml/2.0\" \
         xmlns:bldg=\"b\" xmlns:gml=\"g\" xmlns:app=\"a\" xmlns:xlink=\"x\">\
         <gml:name>Town &amp; hill</gml:name><gml:boundedBy><gml:Envelope srsName=\"{system}\" \
         srsDimension=\"3\"/></gml:boundedBy>{inside}</core:CityModel>"
    )
    .into_bytes()
}

const METRES: &str = "http://www.opengis.net/def/crs/EPSG/0/6677";

/// A building twice: a coarse block, and a roof and a wall that its solid only names.
fn building() -> String {
    let block = square("b1", "0 0 0 10 0 0 10 10 0 0 10 0 0 0 0");
    let roof = square("p1", "0 0 5 10 0 5 10 10 5 0 10 5 0 0 5");
    let wall = square("p2", "0 0 0 10 0 0 10 0 5 0 0 5 0 0 0").replace(
        "</gml:Polygon>",
        "<gml:interior><gml:LinearRing><gml:posList>2 0 1 2 0 2 3 0 2 3 0 1 2 0 1\
         </gml:posList></gml:LinearRing></gml:interior></gml:Polygon>",
    );
    format!(
        "<core:cityObjectMember><bldg:Building gml:id=\"h\">\
         <bldg:lod1Solid><gml:Solid><gml:exterior><gml:CompositeSurface><gml:surfaceMember>{block}\
         </gml:surfaceMember></gml:CompositeSurface></gml:exterior></gml:Solid></bldg:lod1Solid>\
         <bldg:lod2Solid><gml:Solid><gml:exterior><gml:CompositeSurface>\
         <gml:surfaceMember xlink:href=\"#p1\"/><gml:surfaceMember xlink:href=\"#p2\"/>\
         </gml:CompositeSurface></gml:exterior></gml:Solid></bldg:lod2Solid>\
         <bldg:boundedBy><bldg:RoofSurface gml:id=\"top\"><bldg:lod2MultiSurface><gml:MultiSurface>\
         <gml:surfaceMember>{roof}</gml:surfaceMember></gml:MultiSurface></bldg:lod2MultiSurface>\
         </bldg:RoofSurface></bldg:boundedBy>\
         <bldg:boundedBy><bldg:WallSurface><bldg:lod2MultiSurface><gml:MultiSurface>\
         <gml:surfaceMember>{wall}</gml:surfaceMember></gml:MultiSurface></bldg:lod2MultiSurface>\
         </bldg:WallSurface></bldg:boundedBy></bldg:Building></core:cityObjectMember>"
    )
}

fn open(d: &[u8]) -> City {
    read(d, &Shelf, &Limits::default()).unwrap()
}

/// The names of the materials and how many triangles each has.
fn parts(c: &City) -> Vec<(String, u32)> {
    let m = &c.mesh;
    let name = |p: &crate::Part| m.materials[p.material.unwrap() as usize].name.clone();
    m.parts.iter().map(|p| (name(p), p.count)).collect()
}

#[test]
fn the_finest_level_is_shown() {
    let d = city(METRES, &building());
    assert!(is_gml(&d) && !is_json(&d));
    let c = open(&d);
    assert_eq!(c.levels, [10, 20]);
    assert_eq!(c.objects["Building"], 1);
    assert_eq!((c.bare, c.outside), (0, 0));
    assert_eq!(c.system.as_deref(), Some(METRES));
    assert_eq!(c.mesh.title.as_deref(), Some("Town & hill"));
    // Two triangles of the roof; the wall with its window has eight corners.
    assert_eq!(parts(&c), [("Roof".into(), 2), ("Wall".into(), 8)]);
    let b = c.mesh.bounds;
    assert_eq!((b.max[0] - b.min[0], b.max[2] - b.min[2]), (10.0, 5.0));
}

#[test]
fn surfaces_have_the_look_of_the_file() {
    let look = "<app:appearanceMember><app:Appearance><app:theme>photo</app:theme>\
        <app:surfaceDataMember><app:ParameterizedTexture><app:imageURI>look/wall.jpg</app:imageURI>\
        <app:target uri=\"#p2\"><app:TexCoordList><app:textureCoordinates ring=\"#p2r\">\
        0 0 1 0 1 1 0 1 0 0</app:textureCoordinates></app:TexCoordList></app:target>\
        </app:ParameterizedTexture></app:surfaceDataMember>\
        <app:surfaceDataMember><app:X3DMaterial><app:diffuseColor>1 0 0</app:diffuseColor>\
        <app:transparency>0.25</app:transparency><app:target>#top</app:target></app:X3DMaterial>\
        </app:surfaceDataMember></app:Appearance></app:appearanceMember>";
    let c = open(&city(METRES, &(building() + look)));
    let m = &c.mesh;
    assert_eq!(m.parts.len(), 2);
    let of = |i: usize| &m.materials[m.parts[i].material.unwrap() as usize];
    assert_eq!(
        (of(0).name.as_str(), of(0).texture),
        ("look/wall.jpg", Some(0))
    );
    assert_eq!(
        (of(1).base_color, of(1).texture),
        ([1.0, 0.0, 0.0, 0.75], None)
    );
    // From the bottom up in the file, from the top down here.
    let uv = m.uvs.as_ref().unwrap();
    let low = m
        .positions
        .iter()
        .zip(uv)
        .filter(|(p, _)| p[2] == 0.0 && p[0] == 0.0);
    assert!(low.map(|(_, t)| *t).any(|t| t == [0.0, 1.0]));
}

#[test]
fn degrees_become_metres() {
    let two = square(
        "a",
        "35.0 139.0 1 35.001 139.0 1 35.001 139.001 1 35.0 139.001 1 35.0 139.0 1",
    );
    let one = format!(
        "<core:cityObjectMember><wtr:WaterBody xmlns:wtr=\"w\"><wtr:lod1MultiSurface>\
         <gml:MultiSurface><gml:surfaceMember>{two}</gml:surfaceMember></gml:MultiSurface>\
         </wtr:lod1MultiSurface></wtr:WaterBody></core:cityObjectMember>"
    );
    let c = open(&city("http://www.opengis.net/def/crs/EPSG/0/6697", &one));
    let b = c.mesh.bounds;
    let size = [b.max[0] - b.min[0], b.max[1] - b.min[1]];
    // A thousandth of a degree there: 91.3 m to the east, 110.9 m to the north.
    assert!(
        (size[0] - 91.3).abs() < 0.1 && (size[1] - 110.95).abs() < 0.1,
        "{size:?}"
    );
    assert_eq!(parts(&c)[0].0, "Water");
}

#[test]
fn copies_stand_in_their_places() {
    let leaf = square("l", "0 0 0 1 0 0 1 1 0 0 1 0 0 0 0");
    let tree = |own: &str, at: &str| {
        format!(
            "<core:cityObjectMember><veg:SolitaryVegetationObject xmlns:veg=\"v\">\
             <veg:lod2ImplicitRepresentation><core:ImplicitGeometry><core:transformationMatrix>\
             2 0 0 0 0 2 0 0 0 0 2 0 0 0 0 1</core:transformationMatrix>{own}<core:referencePoint>\
             <gml:Point><gml:pos>{at}</gml:pos></gml:Point></core:referencePoint>\
             </core:ImplicitGeometry></veg:lod2ImplicitRepresentation>\
             </veg:SolitaryVegetationObject></core:cityObjectMember>"
        )
    };
    let all = tree("<core:relativeGMLGeometry xlink:href=\"#m\"/>", "100 0 0")
        + &tree(
            &format!(
                "<core:relativeGMLGeometry><gml:MultiSurface gml:id=\"m\"><gml:surfaceMember>{leaf}\
                 </gml:surfaceMember></gml:MultiSurface></core:relativeGMLGeometry>"
            ),
            "0 0 0",
        )
        + &tree("<core:libraryObject>tree.3ds</core:libraryObject>", "0 9 0");
    let c = open(&city(METRES, &all));
    assert_eq!((c.outside, c.bare), (1, 1));
    assert_eq!(parts(&c), [("Plant".into(), 4)]);
    let b = c.mesh.bounds;
    assert_eq!((b.max[0] - b.min[0], b.max[1] - b.min[1]), (102.0, 2.0));
}

const JSON: &str = r#"{"type":"CityJSON","version":"1.1",
 "transform":{"scale":[0.01,0.01,0.01],"translate":[500000,200000,0]},
 "metadata":{"referenceSystem":"https://www.opengis.net/def/crs/EPSG/0/7415","title":"Block"},
 "CityObjects":{
  "a":{"type":"Building","children":["b"],"geometry":[{"type":"MultiSurface","lod":"1.2",
   "boundaries":[[[0,1,2,3]]]}]},
  "b":{"type":"BuildingPart","parents":["a"],"geometry":[{"type":"Solid","lod":"2.2",
   "boundaries":[[[[0,1,2,3]],[[0,1,5,4]]]],
   "semantics":{"surfaces":[{"type":"RoofSurface"},{"type":"WallSurface"}],"values":[[1,0]]},
   "material":{"x":{"values":[[null,0]]}},
   "texture":{"x":{"values":[[[[0,0,1,2,3]],[[null]]]]}}}]},
  "t":{"type":"SolitaryVegetationObject","geometry":[{"type":"GeometryInstance","template":0,
   "boundaries":[1],"transformationMatrix":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]}]},
  "e":{"type":"CityFurniture"}},
 "vertices":[[0,0,0],[1000,0,0],[1000,1000,0],[0,1000,0],[0,0,500],[1000,0,500]],
 "appearance":{"materials":[{"name":"red","diffuseColor":[1,0,0]}],
  "textures":[{"type":"JPG","image":"look/wall.jpg"}],
  "vertices-texture":[[0,0],[1,0],[1,1],[0,1]]},
 "geometry-templates":{"templates":[{"type":"MultiSurface","lod":2,"boundaries":[[[0,1,2]]]}],
  "vertices-templates":[[0,0,0],[1,0,0],[0,0,3]]}}"#;

#[test]
fn a_city_in_json() {
    assert!(is_json(JSON.as_bytes()) && !is_gml(JSON.as_bytes()));
    let c = open(JSON.as_bytes());
    assert_eq!(c.levels, [12, 20, 22]);
    assert_eq!((c.objects.len(), c.objects["Building"], c.bare), (3, 1, 1));
    assert_eq!(c.mesh.title.as_deref(), Some("Block"));
    let names: Vec<_> = parts(&c);
    let wall = ("look/wall.jpg".to_owned(), 2);
    assert_eq!(names, [wall, ("red".into(), 2), ("Plant".into(), 1)]);
    let b = c.mesh.bounds;
    assert_eq!((b.max[0] - b.min[0], b.max[2] - b.min[2]), (11.0, 5.0));
}

#[test]
fn features_one_a_line() {
    let head = r#"{"type":"CityJSON","version":"2.0","CityObjects":{},"vertices":[],
        "transform":{"scale":[1,1,1],"translate":[0,0,0]}}"#
        .replace('\n', "");
    let one = |x: u32| {
        format!(
            r#"{{"type":"CityJSONFeature","id":"i{x}","CityObjects":{{"i{x}":{{"type":"LandUse",
            "geometry":[{{"type":"MultiSurface","lod":"1","boundaries":[[[0,1,2]]]}}]}}}},
            "vertices":[[{x},0,0],[{},0,0],[{x},1,0]]}}"#,
            x + 1
        )
        .replace('\n', "")
    };
    let all = [head, one(0), one(4)].join("\n");
    assert!(is_json(all.as_bytes()));
    let c = open(all.as_bytes());
    assert_eq!((parts(&c), c.torn), (vec![("Land".into(), 2)], false));
    assert_eq!(c.mesh.bounds.max[0] - c.mesh.bounds.min[0], 5.0);
    let c = open(&all.as_bytes()[..all.len() - 20]);
    assert_eq!((parts(&c), c.torn), (vec![("Land".into(), 1)], true));
}

#[test]
fn nothing_to_show_is_an_error() {
    let bare = "<core:cityObjectMember><bldg:Building/></core:cityObjectMember>";
    let e = read(&city(METRES, bare), &NoResolver, &Limits::default()).unwrap_err();
    assert!(matches!(e, crate::Error::Empty), "{e}");
    assert!(read(b"<a/>", &NoResolver, &Limits::default()).is_err());
    for n in (0..JSON.len()).step_by(37) {
        let _ = read(&JSON.as_bytes()[..n], &NoResolver, &Limits::default());
    }
}
