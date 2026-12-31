import { useState } from 'react'
import { absoluteTemplatePreviewUrl, type TemplateItem } from '../../api/templateLibrary'
import { TemplateArtwork } from './TemplateArtwork'

type CoverLayout = 'portrait' | 'landscape'

export function TemplateCover({ item, layout = 'landscape' }: { item: TemplateItem; layout?: CoverLayout }) {
  const [failedImage, setFailedImage] = useState<string | null>(null)
  const [failedVideo, setFailedVideo] = useState<string | null>(null)
  const imageUrl = item.previewImageUrl ? absoluteTemplatePreviewUrl(item.previewImageUrl) : null
  const videoUrl = item.previewVideoUrl ? absoluteTemplatePreviewUrl(item.previewVideoUrl) : null
  const showImage = Boolean(imageUrl) && imageUrl !== failedImage
  const showVideo = !showImage && Boolean(videoUrl) && videoUrl !== failedVideo
  const mediaClass = 'absolute inset-0 h-full w-full object-cover'

  return <span className="absolute inset-0 overflow-hidden">
    <TemplateArtwork item={item} layout={layout} />
    {showImage && <img src={imageUrl ?? undefined} alt="" loading="lazy" onError={() => setFailedImage(imageUrl)} className={mediaClass} />}
    {showVideo && <video muted playsInline preload="metadata" src={videoUrl ?? undefined} onError={() => setFailedVideo(videoUrl)} className={mediaClass} />}
  </span>
}
