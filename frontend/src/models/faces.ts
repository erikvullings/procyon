import type { EnableFacesRequestDto } from '../api/generated/models/enableFacesRequestDto';
import type { FaceClusterDto } from '../api/generated/models/faceClusterDto';
import type { FaceClusterPageDto } from '../api/generated/models/faceClusterPageDto';
import type { FaceDetailDto } from '../api/generated/models/faceDetailDto';
import type { FacePackDto } from '../api/generated/models/facePackDto';
import type { FacePackInfoDto } from '../api/generated/models/facePackInfoDto';
import type { FacesComponentStatusDto } from '../api/generated/models/facesComponentStatusDto';
import type { RejectFacesResponseDto } from '../api/generated/models/rejectFacesResponseDto';
import type { RemoveFacesResponseDto } from '../api/generated/models/removeFacesResponseDto';

/** Face recognition types (task 0427): an opt-in component, face clusters and people. */
export type FacePack = FacePackDto;
export type FacePackInfo = FacePackInfoDto;
/** What is turned on, installed and ready; never implied by the photo index being there. */
export type FacesComponentStatus = FacesComponentStatusDto;
export type EnableFacesRequest = EnableFacesRequestDto;
/** Removal erases all face data; `workerDataErased` is false when the worker was unreachable. */
export type RemoveFacesResult = RemoveFacesResponseDto;
/** A suggested group of faces: named by the person, never automatically. */
export type FaceCluster = FaceClusterDto;
export type FaceClusterPage = FaceClusterPageDto;
export type FaceDetail = FaceDetailDto;
export type RejectFacesResult = RejectFacesResponseDto;
