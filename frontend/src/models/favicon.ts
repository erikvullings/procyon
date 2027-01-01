/** A website icon set (task 0569). Mirrors the backend's favicon transport types. */
import type { CreateFaviconRequestDto } from '../api/generated/models/createFaviconRequestDto';
import type { CreateFaviconResponseDto } from '../api/generated/models/createFaviconResponseDto';
import type { FaviconConflictDto } from '../api/generated/models/faviconConflictDto';

export type CreateFaviconRequest = CreateFaviconRequestDto;
export type CreateFaviconResult = CreateFaviconResponseDto;
export type FaviconConflict = FaviconConflictDto;
