static const FFBitStreamFilter * const bitstream_filters[] = {
    &ff_av1_frame_merge_bsf,
    &ff_evc_frame_merge_bsf,
    &ff_media100_to_mjpegb_bsf,
    &ff_vp9_superframe_split_bsf,
    &ff_source_bsf,
    &ff_sink_bsf,
    NULL };
