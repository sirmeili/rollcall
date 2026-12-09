"""Print Requests' one interface (ADR-0023).

A `PrintRequests` is made for each HTTP request around its database session, with the app's
parts built once at start. Each action takes the caller and plain inputs, checks every
permission itself and returns plain dataclasses already filtered for the caller. Every
refusal is a `Refused`. The inputs' dataclasses and their limits are here too, for the
routes to check a body against. Each group of actions lives in its own module: reading, requesting,
moving, changing photos, changing holds, marking requests Next to print, fixing print
jobs, correcting what a print job used, and collecting (collections, ADR-0031).

The command line has no HTTP request or caller: access to the server's shell is its
permission. It reads every stored 3MF again through `reparse_model_files`, which commits.
"""

from rollcall.db.request_models import (
    CHOICE_NOTE_MAX,
    COLLECTION_DESCRIPTION_MAX,
    COLLECTION_NAME_MAX,
    FILE_NAME_MAX,
    LABELS_MAX,
    LINK_MAX,
    NOTES_MAX,
    TITLE_MAX,
)
from rollcall.print_requests.changing_holds import ChangingHolds
from rollcall.print_requests.changing_photos import ChangingPhotos, PhotoUpload, StoredPhoto
from rollcall.print_requests.choices import ChoiceInput
from rollcall.print_requests.collecting import Collecting
from rollcall.print_requests.collection_filter import (
    EVERYONE,
    ME,
    CollectionFilter,
    FilteredTotals,
    OwnerTotals,
    owner_choice,
)
from rollcall.print_requests.collection_requests import CollectionRequest
from rollcall.print_requests.collection_totals import CollectionTotals, JobTotals
from rollcall.print_requests.collection_views import (
    CollectedJob,
    CollectionDetail,
    CollectionRow,
    Owner,
)
from rollcall.print_requests.collections import CollectionFields
from rollcall.print_requests.correcting_usage import CorrectingUsage
from rollcall.print_requests.files import ModelFiles, files_dir
from rollcall.print_requests.fixing_jobs import FixingJobs
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.marking import Marking
from rollcall.print_requests.moving import Moving
from rollcall.print_requests.parts import Clock, Parts
from rollcall.print_requests.photos import MAX_PHOTOS
from rollcall.print_requests.printing import JOB_COUNT_MAX, JOB_COUNT_MIN
from rollcall.print_requests.read import Tab
from rollcall.print_requests.reading import Reading
from rollcall.print_requests.refused import Kind, Refused
from rollcall.print_requests.reparse import Reparsed, reparse_model_files
from rollcall.print_requests.requesting import ModelUpload, Requesting, StoredModel
from rollcall.print_requests.rules import RequestFields
from rollcall.print_requests.suggestions import SuggestedDetails
from rollcall.print_requests.usage_views import SpoolUsage
from rollcall.print_requests.views import (
    AllowedMove,
    AttemptJobs,
    ChoiceDetail,
    HistoryEntry,
    Hold,
    Mark,
    ModelFile,
    Photo,
    Progress,
    RequestDetail,
    Requester,
    RequestJob,
    RequestRow,
    ShoppingStage,
    Swatch,
)
from rollcall.services.catalog_read import SimilarColor


class PrintRequests(
    Reading,
    Requesting,
    Moving,
    ChangingPhotos,
    ChangingHolds,
    Marking,
    FixingJobs,
    CorrectingUsage,
    Collecting,
):
    """Everything a person can do to print requests, and reading them."""


__all__ = [
    "CHOICE_NOTE_MAX",
    "COLLECTION_DESCRIPTION_MAX",
    "COLLECTION_NAME_MAX",
    "EVERYONE",
    "FILE_NAME_MAX",
    "JOB_COUNT_MAX",
    "JOB_COUNT_MIN",
    "LABELS_MAX",
    "LINK_MAX",
    "MAX_PHOTOS",
    "ME",
    "NOTES_MAX",
    "TITLE_MAX",
    "AllowedMove",
    "AttemptJobs",
    "ChoiceDetail",
    "ChoiceInput",
    "Clock",
    "CollectedJob",
    "CollectionDetail",
    "CollectionFields",
    "CollectionFilter",
    "CollectionRequest",
    "CollectionRow",
    "CollectionTotals",
    "FilteredTotals",
    "Gate",
    "HistoryEntry",
    "JobTotals",
    "Hold",
    "Kind",
    "Mark",
    "ModelFile",
    "ModelFiles",
    "ModelUpload",
    "Owner",
    "OwnerTotals",
    "Parts",
    "Photo",
    "PhotoUpload",
    "PrintRequests",
    "Progress",
    "Refused",
    "RequestFields",
    "RequestDetail",
    "RequestJob",
    "RequestRow",
    "Reparsed",
    "Requester",
    "ShoppingStage",
    "SimilarColor",
    "SpoolUsage",
    "StoredModel",
    "StoredPhoto",
    "SuggestedDetails",
    "Swatch",
    "Tab",
    "files_dir",
    "owner_choice",
    "reparse_model_files",
]
