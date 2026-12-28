import { describe, expect, it } from 'vitest';
import { formatArea, formatDistance, measure, measureGeoJson } from './measure';

describe('measure (task 0532)', () => {
  it('measures a path along the WGS84 ellipsoid', () => {
    // One degree of longitude on the equator, then one of latitude.
    const found = measure(
      [
        [0, 0],
        [1, 0],
        [1, 1],
      ],
      false,
    );
    expect(found.length).toBeCloseTo(111_319.491 + 110_574.389, 0);
    expect(found.area).toBeUndefined();
  });

  it('closes a shape for its perimeter and area, whatever the direction', () => {
    const square: [number, number][] = [
      [0, 0],
      [1, 0],
      [1, 1],
      [0, 1],
    ];
    for (const points of [square, [...square].reverse()]) {
      const found = measure(points, true);
      expect(found.area).toBeCloseTo(12_308_778_361, -4);
      expect(found.length).toBeGreaterThan(measure(points, false).length + 110_000);
    }
  });

  it('takes the short way across the date line', () => {
    expect(
      measure(
        [
          [179.5, 0],
          [-179.5, 0],
        ],
        false,
      ).length,
    ).toBeCloseTo(111_319.491, 0);
  });

  it('draws the line, the closed shape and the points', () => {
    const points: [number, number][] = [
      [0, 0],
      [1, 0],
      [1, 1],
    ];
    expect(measureGeoJson(points, false).features.map((f) => f.geometry.type)).toEqual([
      'LineString',
      'Point',
      'Point',
      'Point',
    ]);
    expect(measureGeoJson(points, true).features[0]?.geometry.type).toBe('Polygon');
    expect(measureGeoJson([], false).features).toEqual([]);
  });

  it('chooses readable units', () => {
    expect(formatDistance(12.4)).toBe('12 m');
    expect(formatDistance(1500)).toMatch(/^1[.,]5 km$/);
    expect(formatArea(950)).toBe('950 m²');
    expect(formatArea(2_500_000)).toMatch(/^2[.,]5 km²$/);
  });
});
