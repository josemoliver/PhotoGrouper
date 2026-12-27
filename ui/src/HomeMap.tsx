import {
  Button,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Field,
  Input,
} from "@fluentui/react-components";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { useEffect, useRef, useState } from "react";
import { parsePlace, type Place } from "./model";

/** Shows the suggested home on a map and lets the user move it. Map images are
 * the one thing the app fetches from the internet, and only while this is open. */
export function HomeMapDialog(props: {
  suggested: Place;
  onSet: (place: Place) => void;
  onClose: () => void;
}) {
  const text = (p: Place) => ({ lat: p.lat.toFixed(5), lon: p.lon.toFixed(5) });
  const [typed, setTyped] = useState(() => text(props.suggested));
  const place = parsePlace(typed.lat, typed.lon);
  // The dialog is drawn in a portal, so the box arrives after the first render.
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const pin = useRef<L.Marker | null>(null);
  const [offline, setOffline] = useState(false);

  useEffect(() => {
    if (!box) return;
    const start: L.LatLngTuple = [props.suggested.lat, props.suggested.lon];
    // No links: following one would replace the app with a web page.
    const map = L.map(box, { attributionControl: false }).setView(start, 14);
    L.control.attribution({ prefix: false }).addTo(map);
    L.tileLayer("https://tile.openstreetmap.org/{z}/{x}/{y}.png", {
      maxZoom: 19,
      attribution: "© OpenStreetMap contributors",
    })
      .on("tileerror", () => setOffline(true))
      .on("tileload", () => setOffline(false))
      .addTo(map);
    const marker = L.marker(start, {
      draggable: true,
      title: "Home",
      icon: L.divIcon({ className: "home-pin", iconSize: [22, 22] }),
    }).addTo(map);
    const moveTo = (at: L.LatLng) => {
      const { lat, lng } = at.wrap();
      setTyped(text({ lat, lon: lng }));
    };
    marker.on("dragend", () => moveTo(marker.getLatLng()));
    map.on("click", (e) => moveTo(e.latlng));
    pin.current = marker;
    const resized = new ResizeObserver(() => map.invalidateSize());
    resized.observe(box);
    return () => {
      resized.disconnect();
      map.remove();
      pin.current = null;
    };
  }, [box, props.suggested.lat, props.suggested.lon]);

  useEffect(() => {
    if (place) pin.current?.setLatLng([place.lat, place.lon]);
  }, [place?.lat, place?.lon]);

  return (
    <Dialog open onOpenChange={(_, d) => !d.open && props.onClose()}>
      <DialogSurface>
        <DialogBody>
          <DialogTitle>Set home location</DialogTitle>
          <DialogContent>
            <p>Drag the pin or click the map to move it, or type the coordinates.</p>
            <div ref={setBox} className="home-map" />
            {offline && (
              <p role="alert">
                The map could not be loaded. You can still type the coordinates.
              </p>
            )}
            <div className="home-fields">
              <Field label="Latitude" validationMessage={place ? undefined : "-90 to 90"}>
                <Input value={typed.lat} onChange={(_, d) => setTyped({ ...typed, lat: d.value })} />
              </Field>
              <Field label="Longitude" validationMessage={place ? undefined : "-180 to 180"}>
                <Input value={typed.lon} onChange={(_, d) => setTyped({ ...typed, lon: d.value })} />
              </Field>
            </div>
            <p className="home-note">
              Map images come from OpenStreetMap, which can see the area you look at. Your photos are
              not sent.
            </p>
          </DialogContent>
          <DialogActions>
            <Button appearance="primary" disabled={!place} onClick={() => place && props.onSet(place)}>
              Set as home
            </Button>
            <Button onClick={props.onClose}>Cancel</Button>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
