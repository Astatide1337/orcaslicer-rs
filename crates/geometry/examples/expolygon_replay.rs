use std::io::{self, BufRead};

use orca_geometry::{ExPolygon, ExPolygonIndices, Point, Polygon};

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut input = line.split_whitespace().map(|text| text.parse::<usize>().unwrap());
        let mut shapes = Vec::new();
        while let Some(count) = input.next() {
            let mut polygon = || Polygon::new(vec![Point::new(0, 0); input.next().unwrap()]);
            let contour = polygon();
            let holes = (1..count).map(|_| polygon()).collect();
            shapes.push(ExPolygon { contour, holes });
        }
        let indices = ExPolygonIndices::new(&shapes).unwrap();
        print!("{}", indices.count());
        for index in 0..indices.count() {
            let id = indices.resolve(index).unwrap();
            print!(
                " {},{},{},{},{}",
                id.shape,
                id.ring,
                id.point,
                indices.flatten(id).unwrap(),
                u8::from(indices.is_last(id).unwrap())
            );
        }
        println!();
    }
    Ok(())
}
