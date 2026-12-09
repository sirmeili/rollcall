"""Print requests as the API returns them: Print Requests' dataclasses mapped onto the
response schemas."""

from rollcall.api.cost_schemas import cost_out
from rollcall.api.request_job_schemas import (
    AttemptJobsOut,
    MarkOut,
    ProgressOut,
    RequestJobOut,
    SpoolUsageOut,
)
from rollcall.api.request_model_schemas import ModelDetailsOut, ModelFileOut, SimilarOut
from rollcall.api.request_schemas import (
    ChoiceOut,
    HistoryOut,
    HoldOut,
    MoveOut,
    PhotoOut,
    RequestCollectionOut,
    RequesterOut,
    RequestOut,
    RequestRowOut,
    ShoppingStageOut,
    SwatchOut,
)
from rollcall.print_requests.interface import (
    ChoiceDetail,
    ModelFile,
    Progress,
    RequestDetail,
    Requester,
    RequestJob,
    RequestRow,
    SuggestedDetails,
)


def _progress_out(progress: Progress | None) -> ProgressOut | None:
    if progress is None:
        return None
    return ProgressOut(
        finished=progress.finished, failed=progress.failed, job_count=progress.job_count
    )


def _requester_out(requester: Requester) -> RequesterOut:
    return RequesterOut(id=requester.id, username=requester.username)


def row_out(row: RequestRow) -> RequestRowOut:
    return RequestRowOut(
        id=row.id,
        title=row.title,
        quantity=row.quantity,
        needed_by=row.needed_by,
        priority=row.priority,
        status=row.status,
        requester=_requester_out(row.requester),
        model=row.model,
        choices=[SwatchOut(name=s.name, hexes=s.hexes) for s in row.choices],
        created_at=row.created_at,
        progress=_progress_out(row.progress),
    )


def _file_out(file: ModelFile | None) -> ModelFileOut | None:
    if file is None:
        return None
    return ModelFileOut(name=file.name, size=file.size, kind=file.kind, missing=file.missing)


def details_out(found: SuggestedDetails | None) -> ModelDetailsOut | None:
    """The stored details, each model filament with its suggested products."""
    if found is None:
        return None
    out = ModelDetailsOut.model_validate(found.details.as_json())
    for filament in out.model_filaments:
        filament.similar = [
            SimilarOut.model_validate(s, from_attributes=True)
            for s in found.suggestions.get(filament.number, [])
        ]
    return out


def _choice_out(choice: ChoiceDetail, sees_suggested_grams: bool) -> ChoiceOut:
    shown = choice.shown
    stage = choice.shopping
    # Given only to Admins: for anyone else the field is left out, not null.
    suggestion = {"suggested_grams": choice.suggested_grams} if sees_suggested_grams else {}
    return ChoiceOut(
        **suggestion,
        id=choice.id,
        kind=shown.kind,
        note=shown.note,
        name=shown.name,
        hexes=shown.hexes,
        material=shown.material,
        product_id=shown.product_id,
        sealed=shown.sealed,
        open=shown.open,
        catalog_color=shown.catalog_color,
        color_name=shown.color_name,
        line=shown.line,
        bambu_code=shown.bambu_code,
        in_catalog=shown.in_catalog,
        multi_color=shown.multi_color,
        similar=[SimilarOut.model_validate(s, from_attributes=True) for s in shown.similar],
        model_filament=choice.model_filament,
        held=choice.held,
        grams=choice.grams,
        short_g=choice.short_g,
        holds=None
        if choice.holds is None
        else [HoldOut.model_validate(h, from_attributes=True) for h in choice.holds],
        available_g=choice.available_g,
        shopping=None
        if stage is None
        else ShoppingStageOut(
            stage=stage.stage,
            product_id=stage.product_id,
            on_order=stage.on_order,
            need=stage.need,
        ),
    )


def _job_out(job: RequestJob) -> RequestJobOut:
    return RequestJobOut(
        id=job.id,
        name=job.name,
        printer_name=job.printer_name,
        started_at=job.started_at,
        ended_at=job.ended_at,
        result=job.result,
        result_corrected=job.result_corrected,
        usage=None
        if job.usage is None
        else [SpoolUsageOut.model_validate(u, from_attributes=True) for u in job.usage],
        filament_cost=None if job.filament_cost is None else cost_out(job.filament_cost),
    )


def request_out(detail: RequestDetail) -> RequestOut:
    return RequestOut(
        id=detail.id,
        title=detail.title,
        notes=detail.notes,
        quantity=detail.quantity,
        needed_by=detail.needed_by,
        priority=detail.priority,
        link=detail.link,
        status=detail.status,
        requester=_requester_out(detail.requester),
        file=_file_out(detail.file),
        model_details=details_out(detail.model_details),
        photos=[PhotoOut(id=p.id, name=p.name, uploaded_at=p.uploaded_at) for p in detail.photos],
        choices=[_choice_out(c, detail.sees_suggested_grams) for c in detail.choices],
        history=[HistoryOut.model_validate(h, from_attributes=True) for h in detail.history],
        created_at=detail.created_at,
        updated_at=detail.updated_at,
        can_edit=detail.may_edit,
        can_change_priority=detail.may_change_priority,
        can_change_photos=detail.may_change_photos,
        can_change_holds=detail.may_change_holds,
        moves=[
            MoveOut(to_status=m.to_status, reason_required=m.reason_required, photos=m.photos)
            for m in detail.moves
        ],
        attempt=detail.attempt,
        store_address=detail.store_address,
        job_count=detail.job_count,
        progress=_progress_out(detail.progress),
        print_jobs=[
            AttemptJobsOut(
                attempt=a.attempt,
                jobs=[_job_out(j) for j in a.jobs],
            )
            for a in detail.print_jobs
        ],
        filament_cost=None if detail.filament_cost is None else cost_out(detail.filament_cost),
        next_to_print=[
            MarkOut(printer_id=m.printer_id, printer_name=m.printer_name)
            for m in detail.next_to_print
        ],
        can_mark_next_to_print=detail.may_mark_next_to_print,
        can_change_job_count=detail.may_change_job_count,
        can_link_print_job=detail.may_link_print_job,
        can_fix_print_jobs=detail.may_fix_print_jobs,
        can_correct_usage=detail.may_correct_usage,
        collection=None
        if detail.collection is None
        else RequestCollectionOut.model_validate(detail.collection, from_attributes=True),
        can_change_collection=detail.may_change_collection,
    )
