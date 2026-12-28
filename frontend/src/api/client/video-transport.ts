import type { Location } from '../../models/location';
import { type VideoSegment, videoSegmentQuery } from '../../models/video';
import { locationParameter } from './media-url';

/** The `GET /api/v1/media/video-segment` URL of one part (task 0519). */
export function buildVideoSegmentUrl(
  baseUrl: string,
  location: Location,
  segment: VideoSegment,
  token: string | undefined,
): string {
  const query = videoSegmentQuery(segment);
  query.set('location', locationParameter(location));
  if (token !== undefined && token.length > 0) query.set('token', token);
  return `${baseUrl}/api/v1/media/video-segment?${query.toString()}`;
}

/** The bytes behind a part URL of either host. */
export async function fetchVideoSegment(url: string, signal?: AbortSignal): Promise<ArrayBuffer> {
  const response = await fetch(url, signal === undefined ? {} : { signal });
  if (!response.ok) throw new Error(`video segment request failed (${response.status})`);
  return response.arrayBuffer();
}
